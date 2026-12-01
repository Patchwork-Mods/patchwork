use async_trait::async_trait;
use patchwork_core::links::{self, HostLink};
use patchwork_core::source::{
    ArtifactFormat, ArtifactLocation, Download, FileChoice, ResolvedMod, Source, SourceContext,
    is_archive_name,
};
use patchwork_core::{Error, Result};

/// Mods downloaded straight from a URL, as in `url:https://example.com/mod.zip`.
/// A `.zip`, `.7z` or `.rar` is unpacked; anything else is deployed as a
/// single file.
///
/// Links to a file host's page about a file (Dropbox, Google Drive,
/// MediaFire, ModDB; see [`patchwork_core::links`]) work too: the mod's id
/// is the page's link, and each download follows it to wherever the file
/// is then. Hosts that turn patchwork away leave the download to the user.
/// A link to a shared folder on a host that can list them can't be added
/// itself; [`Source::choices`] lists what's in it to pick from instead.
///
/// A URL is checked for a file when it's resolved (a web page is turned
/// down), but nothing checks whether what's at it changes, other than the
/// lockfile's hash.
pub struct UrlSource;

fn error(message: String) -> Error {
    Error::Source {
        source_id: "url".to_owned(),
        message,
    }
}

/// What to call a file in a profile: its name without the extension.
fn stem(file_name: &str) -> &str {
    file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem)
}

fn format_of(file_name: &str) -> ArtifactFormat {
    if is_archive_name(file_name) {
        ArtifactFormat::Archive
    } else {
        ArtifactFormat::File
    }
}

fn resolved(
    id: String,
    name: String,
    artifact: ArtifactLocation,
    format: ArtifactFormat,
) -> ResolvedMod {
    ResolvedMod {
        id,
        name,
        version: None,
        artifact,
        format,
        dependencies: Vec::new(),
        soft_dependencies: Vec::new(),
        incompatible: Default::default(),
        game_versions: None,
        env: Default::default(),
        kind: None,
    }
}

/// Whether a file in a shared folder looks like something other than a
/// mod, like the mod's manual or a screenshot, by its extension.
fn looks_like_not_mod(file_name: &str) -> bool {
    const NOT_MODS: &[&str] = &[
        "pdf", "txt", "md", "rtf", "doc", "docx", "odt", "htm", "html", "png", "jpg", "jpeg",
        "gif", "webp", "bmp", "svg", "mp4", "mkv", "webm", "mov", "avi",
    ];
    file_name
        .rsplit_once('.')
        .is_some_and(|(_, ext)| NOT_MODS.iter().any(|n| ext.eq_ignore_ascii_case(n)))
}

/// Starts downloading `url` (then stops) to check there's a file there, so
/// a link to a web page, like a shared folder or a mod's page, is turned
/// down when it's added rather than when it's deployed.
async fn check_file(url: &str) -> Result<Option<String>> {
    let response = patchwork_core::http_get(url)
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|result| Error::Reqwest {
            url: url.to_owned(),
            result,
        })?;
    if patchwork_core::is_web_page(&response) {
        return Err(error(format!(
            "{url} is a web page, not a file; link to the file itself (if it's a folder, \
             open it and copy the link to the file you want)"
        )));
    }
    Ok(response
        .headers()
        .get(reqwest::header::CONTENT_DISPOSITION)
        .and_then(|v| v.to_str().ok())
        .and_then(links::disposition_file_name)
        .filter(|name| !stem(name).is_empty()))
}

/// A link on a file host. Its file is a [`ArtifactLocation::Source`] one,
/// since the host's download links expire.
async fn resolve_hosted(hosted: HostLink) -> Result<ResolvedMod> {
    let file = if hosted.browser_only() {
        hosted.file.clone()
    } else {
        match hosted.file_name().await {
            Ok(file) => Some(file),
            Err(e) if links::refused(&e) => hosted.file.clone(),
            Err(e) => return Err(e),
        }
    };
    let (name, file_name, format) = match file {
        Some(file) => (stem(&file).to_owned(), file.clone(), format_of(&file)),
        None => {
            let format = hosted.format().ok_or_else(|| {
                error(format!(
                    "{} won't let patchwork see what file {} is; download it yourself and \
                     add it as a local file",
                    hosted.host_name(),
                    hosted.link
                ))
            })?;
            // the last part of a page's link is usually the file's title
            let title = ArtifactLocation::Url {
                url: hosted.link.trim_end_matches('/').to_owned(),
            }
            .file_name();
            (title.clone(), title, format)
        }
    };
    if name.is_empty() {
        return Err(error(format!("couldn't tell what file {} is", hosted.link)));
    }
    let artifact = ArtifactLocation::Source {
        file: hosted.link.clone(),
        name: file_name,
    };
    Ok(resolved(hosted.link, name, artifact, format))
}

#[async_trait]
impl Source for UrlSource {
    fn id(&self) -> &str {
        "url"
    }

    async fn resolve(
        &self,
        ctx: &SourceContext<'_>,
        id: &str,
        version: Option<&str>,
    ) -> Result<ResolvedMod> {
        if version.is_some() {
            return Err(error("direct downloads don't have versions".to_owned()));
        }
        if !(id.starts_with("https://") || id.starts_with("http://")) {
            return Err(error(format!("`{id}` isn't an http(s) URL")));
        }
        if let Some(folder) = ctx.links.folder(id) {
            return Err(error(format!(
                "{} is a folder on {}; add one of the files in it instead",
                folder.link,
                folder.host_name()
            )));
        }
        if let Some(hosted) = ctx.links.find(id) {
            return resolve_hosted(hosted).await;
        }
        let artifact = ArtifactLocation::Url { url: id.to_owned() };
        let mut file_name = artifact.file_name();
        if stem(&file_name).is_empty() {
            return Err(error(format!("{id} doesn't end in a file name")));
        }
        // The server's name for the file, which can say more than the
        // link's (GitHub's `.../archive/refs/heads/main.zip` is
        // `<repo>-main.zip`).
        if let Some(named) = check_file(id).await? {
            file_name = named;
        }
        let name = stem(&file_name);
        let format = format_of(&file_name);
        Ok(resolved(id.to_owned(), name.to_owned(), artifact, format))
    }

    async fn download(&self, ctx: &SourceContext<'_>, _id: &str, file: &str) -> Result<Download> {
        let hosted = ctx.links.find(file).ok_or_else(|| {
            error(format!(
                "no file host patchwork knows has {file} any more; add the mod again"
            ))
        })?;
        let needs_user = || Download::NeedsUser {
            page: hosted.link.clone(),
        };
        if hosted.browser_only() {
            return Ok(needs_user());
        }
        match hosted.direct().await {
            Ok(direct) => Ok(Download::Url(direct.url)),
            Err(e) if links::refused(&e) => Ok(needs_user()),
            Err(e) => Err(e),
        }
    }

    /// What's in `id`, if it's a link to a shared folder: its files, and
    /// folders that list theirs the same way.
    async fn choices(&self, ctx: &SourceContext<'_>, id: &str) -> Result<Vec<FileChoice>> {
        let Some(folder) = ctx.links.folder(id) else {
            return Ok(Vec::new());
        };
        Ok(folder
            .list()
            .await?
            .entries
            .into_iter()
            .map(|entry| FileChoice {
                not_mod: !entry.folder && looks_like_not_mod(&entry.name),
                id: entry.link,
                name: entry.name,
                size: entry.size,
                description: None,
                folder: entry.folder,
            })
            .collect())
    }

    fn mod_url(
        &self,
        _ctx: &SourceContext<'_>,
        id: &str,
        _version: Option<&str>,
    ) -> Option<String> {
        Some(id.to_owned())
    }
}

#[cfg(test)]
mod tests;
