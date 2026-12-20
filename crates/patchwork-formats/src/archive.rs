use std::fs::File;
use std::io::{self, Cursor, Write};
use std::path::Path;

use async_trait::async_trait;
use patchwork_core::Result;
use patchwork_core::hash::ContentHash;
use patchwork_core::lock::Lockfile;
use patchwork_core::profile::{PROFILE_SCHEMA, Profile};
use patchwork_core::relpath::RelPath;
use patchwork_core::share::{Bundled, FormatContext, ProfileFormat, STARTING_FILES, SharedProfile};
use patchwork_core::source::ArtifactFormat;
use uuid::Uuid;
use zip::write::SimpleFileOptions;

use crate::mrpack::unpack;
use crate::{read_zip_entry, zip_contains};

const ID: &str = "patchwork";
const PROFILE: &str = "profile.toml";
const LOCK: &str = "profile.lock";
const FILES: &str = "files/";
const STARTING: &str = "starting/";

fn error(message: impl Into<String>) -> patchwork_core::Error {
    crate::error(ID, message)
}

/// patchwork's own format: a zip holding the profile, its lockfile and the
/// files of any local mods, so the exact setup can be reproduced elsewhere.
///
/// - `profile.toml`, `profile.lock`: as they are on disk
/// - `files/<hash>/<name>`: each local mod, keyed by its locked hash
/// - `starting/`: the profile's starting files, if it has any (older
///   builds leave them out)
pub struct Archive;

#[async_trait]
impl ProfileFormat for Archive {
    fn id(&self) -> &str {
        ID
    }

    fn description(&self) -> String {
        tr!("archive-description")
    }

    fn extension(&self) -> Option<&str> {
        Some("zip")
    }

    fn needs_lock(&self) -> bool {
        true
    }

    fn detect(&self, input: &[u8]) -> bool {
        zip_contains(input, PROFILE)
    }

    fn name(&self, input: &[u8]) -> Option<String> {
        let text = crate::zip_entry(input, PROFILE)?;
        toml::from_str::<crate::Named>(&text).ok().map(|n| n.name)
    }

    async fn export(&self, _ctx: &FormatContext<'_>, shared: &SharedProfile) -> Result<Vec<u8>> {
        let mut profile = Profile {
            schema: PROFILE_SCHEMA,
            id: shared.id.unwrap_or_else(Uuid::new_v4),
            game: shared.game.clone().unwrap_or_default(),
            name: shared.name.clone().unwrap_or_default(),
            hidden_tags: shared.hidden_tags.clone().unwrap_or_default(),
            shown_tags: shared.shown_tags.clone().unwrap_or_default(),
            env: Default::default(),
            channel: shared.channel.unwrap_or_default(),
            // they're in the zip as files, which is all an import needs
            starting_files: None,
            folders: shared.folders.clone().unwrap_or_default(),
            includes: Vec::new(),
            mods: shared.mods.clone(),
            ext: shared.ext.clone().unwrap_or_default(),
            accepts: Default::default(),
            without: Default::default(),
            with: Default::default(),
            not_needed: Default::default(),
            disabled_dependencies: Default::default(),
            dependency_versions: Default::default(),
            config: shared.config.clone().unwrap_or_default(),
            // only a synced profile syncs settings, and an import isn't
            synced: Vec::new(),
            personal_config: Default::default(),
            naming: Default::default(),
        };
        // the oldest schema that has everything in it, so older builds can
        // import it
        profile.schema = profile.saved_schema();
        let zip_error = |e: zip::result::ZipError| error(e.to_string());
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = SimpleFileOptions::default().large_file(true);

        let text = toml::to_string_pretty(&profile).map_err(|e| error(e.to_string()))?;
        zip.start_file(PROFILE, options).map_err(zip_error)?;
        zip.write_all(text.as_bytes())
            .map_err(|e| error(e.to_string()))?;
        if let Some(lock) = &shared.lock {
            let text = toml::to_string_pretty(lock).map_err(|e| error(e.to_string()))?;
            zip.start_file(LOCK, options).map_err(zip_error)?;
            zip.write_all(text.as_bytes())
                .map_err(|e| error(e.to_string()))?;
        }

        let starting = shared
            .starting_files
            .iter()
            .map(|b| (STARTING.trim_end_matches('/').to_owned(), b));
        let files = shared
            .bundled
            .iter()
            .map(|(hash, b)| (format!("{FILES}{hash}/{}", b.name), b));
        for (prefix, bundled) in files.chain(starting) {
            if bundled.path.is_dir() {
                for entry in walkdir::WalkDir::new(&bundled.path).sort_by_file_name() {
                    let entry = entry.map_err(|e| error(e.to_string()))?;
                    if !entry.file_type().is_file() {
                        continue;
                    }
                    let rel = entry
                        .path()
                        .strip_prefix(&bundled.path)
                        .expect("walkdir yields paths under its root")
                        .to_string_lossy()
                        .replace('\\', "/");
                    zip.start_file(format!("{prefix}/{rel}"), options)
                        .map_err(zip_error)?;
                    copy_into(entry.path(), &mut zip)?;
                }
            } else {
                zip.start_file(prefix, options).map_err(zip_error)?;
                copy_into(&bundled.path, &mut zip)?;
            }
        }
        Ok(zip.finish().map_err(zip_error)?.into_inner())
    }

    async fn import(&self, ctx: &FormatContext<'_>, input: &[u8]) -> Result<SharedProfile> {
        let mut zip = zip::ZipArchive::new(Cursor::new(input)).map_err(|e| error(e.to_string()))?;
        let profile: Profile = toml::from_str(
            &read_zip_entry(&mut zip, PROFILE)
                .map_err(error)?
                .ok_or_else(|| error(tr!("archive-not-a-profile", file = PROFILE)))?,
        )
        .map_err(|e| error(format!("{PROFILE}: {e}")))?;
        if profile.schema > PROFILE_SCHEMA {
            return Err(error(tr!(
                "archive-newer-schema",
                found = profile.schema,
                supported = PROFILE_SCHEMA
            )));
        }
        let lock: Option<Lockfile> = read_zip_entry(&mut zip, LOCK)
            .map_err(error)?
            .map(|text| toml::from_str(&text))
            .transpose()
            .map_err(|e| error(format!("{LOCK}: {e}")))?;

        let mut shared = SharedProfile {
            game: Some(profile.game),
            name: Some(profile.name),
            id: Some(profile.id),
            mods: profile.mods,
            hidden_tags: Some(profile.hidden_tags),
            shown_tags: Some(profile.shown_tags),
            ext: Some(profile.ext),
            config: Some(profile.config),
            channel: Some(profile.channel),
            folders: Some(profile.folders),
            lock,
            ..Default::default()
        };
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i).map_err(|e| error(e.to_string()))?;
            let entry_name = entry.name().map_err(|e| error(e.to_string()))?.into_owned();
            if entry.is_dir() {
                continue;
            }
            if let Some(rest) = entry_name.strip_prefix(STARTING) {
                let rel = RelPath::new(rest)
                    .map_err(|e| error(tr!("archive-bad-entry", entry = e.to_string())))?;
                let dir = ctx.scratch.join("starting");
                unpack(&mut entry, &rel.under(&dir))?;
                shared.starting_files.get_or_insert_with(|| Bundled {
                    path: dir,
                    name: STARTING_FILES.to_owned(),
                    format: Some(ArtifactFormat::Dir),
                });
                continue;
            }
            let Some(rest) = entry_name.strip_prefix(FILES) else {
                continue;
            };
            let rel = RelPath::new(rest)
                .map_err(|e| error(tr!("archive-bad-entry", entry = e.to_string())))?;
            let mut parts = rel.as_str().splitn(3, '/');
            let (Some(hash), Some(name)) = (parts.next(), parts.next()) else {
                return Err(error(tr!("archive-bad-entry", entry = entry_name.as_str())));
            };
            let hash: ContentHash = hash
                .parse()
                .map_err(|_| error(tr!("archive-bad-entry", entry = entry_name.as_str())))?;
            shared.bundled.entry(hash).or_insert_with(|| Bundled {
                path: ctx.scratch.join(hash.to_string()).join(name),
                name: name.to_owned(),
                format: None,
            });

            unpack(&mut entry, &rel.under(ctx.scratch))?;
        }
        Ok(shared)
    }
}

fn copy_into(path: &Path, out: &mut impl Write) -> Result<()> {
    let mut file = File::open(path).map_err(|e| error(format!("{}: {e}", path.display())))?;
    io::copy(&mut file, out).map_err(|e| error(format!("{}: {e}", path.display())))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_the_profile_without_importing_it() {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(PROFILE, SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"schema = 99\nname = \"Cave Run\"\n[[mods]]\nnot = \"read\"\n")
            .unwrap();
        let input = zip.finish().unwrap().into_inner();
        assert!(Archive.detect(&input));
        assert_eq!(Archive.name(&input).as_deref(), Some("Cave Run"));
        assert_eq!(Archive.name(b"not a zip"), None);
    }
}
