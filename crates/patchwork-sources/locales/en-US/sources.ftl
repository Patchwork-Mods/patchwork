# The built-in mod sources' text (patchwork-sources). See core.ftl for how
# these files work.

## Links and local files

url-unknown-file = couldn't tell what file { $link } is
url-no-versions = direct downloads don't have versions
url-not-http = `{ $id }` isn't an http(s) URL
url-folder = { $link } is a folder on { $host }; add one of the files in it instead
url-no-file-name = { $id } doesn't end in a file name
url-host-gone = no file host patchwork knows has { $file } any more; add the mod again
local-no-versions = local mods don't have versions
local-no-file-name = { $path } has no file name
url-hidden-file = { $host } won't let patchwork see what file { $link } is; download it yourself and add it as a local file
url-web-page = { $url } is a web page, not a file; link to the file itself (if it's a folder, open it and copy the link to the file you want)

## GitHub

github-bad-id = `{ $id }` isn't `owner/repo` or `owner/repo/file pattern`
github-bad-name = `{ $name }` in `{ $id }` isn't a GitHub name
github-no-release = { $repo } has no release `{ $tag }`
github-no-matching-release = no release of { $repo } has a file matching `{ $pattern }`
github-no-releases = { $repo } has no releases with files
# A file to pick from a release. $wildcard is "true" when $pattern has a *
# in it, which stands for the parts that change from one release to the next.
github-file-from = { $wildcard ->
    [true] From { $tag }; updates pick { $pattern }
   *[false] From { $tag }; updates pick files named exactly { $pattern }
}
github-token-refused = GitHub doesn't accept the access token
github-rate-limited = { $minutes ->
    [one] GitHub's limit on requests is used up; try again in a minute, or set an access token (patchwork config set github.token) for a higher limit
   *[other] GitHub's limit on requests is used up; try again in { $minutes } minutes, or set an access token (patchwork config set github.token) for a higher limit
}
github-rate-limited-later = GitHub's limit on requests is used up; try again later, or set an access token (patchwork config set github.token) for a higher limit
github-no-repo = there's no GitHub repo { $repo } (or it's private)
github-unknown-token = GitHub doesn't know this token
github-signed-in = Signed in as { $user }
github-no-matching-file = { $tag } of { $repo } has no file matching `{ $pattern }`
github-no-files = { $tag } of { $repo } has no files
github-which-file = { $repo }'s releases have more than one file, so say which: { $ids }

## mod.io

modio-not-for-game = { $game } isn't on mod.io (no [sources.modio] in its definition)
modio-needs-key = source `modio`: mod.io needs an API key; add one in Settings, or with `patchwork config set modio.api_key <key>` (make a read-only one at https://mod.io/me/access)
modio-needs-key-title = mod.io needs an API key
modio-needs-key-detail = mod.io only lets patchwork look up and download mods with an API key of your own. Make a read-only one at https://mod.io/me/access and paste it into Settings, under mod.io.
modio-closed = { $game } doesn't let apps other than its own get its mods from mod.io
modio-no-mod = there's no mod `{ $id }` for { $game }
modio-no-file = mod { $id } has no file { $file }
modio-no-game = mod.io has no game `{ $game }`
modio-key-accepted = mod.io accepts this API key
modio-token-accepted = mod.io accepts this access token
modio-paid = { $game } only lets players who've paid download its mods, which patchwork can't do yet
modio-signed-in-only = { $game } only lets signed-in players download its mods; add a mod.io access token in Settings, or with `patchwork config set modio.access_token <token>` (make a read-only OAuth token at https://mod.io/me/access)
modio-no-platform-file = { $name } has no file for { $platform }
modio-no-version = { $name } has no version { $version }
modio-no-link = mod.io gave no download link for { $id }
modio-other-game = { $url } is a mod for { $game }, not { $expected }
modio-key-refused = mod.io doesn't accept this API key
modio-token-refused = mod.io doesn't accept this access token; it may have expired or been revoked
modio-rate-limited = mod.io says too many requests have been made with these credentials; try again in a minute
gamebanana-not-for-game = { $game } isn't on GameBanana (no [sources.gamebanana] in its definition)
gamebanana-bad-id = `{ $id }` isn't a GameBanana mod; ids are the number in a mod page's address, like 53687 for gamebanana.com/mods/53687
gamebanana-no-mod = GameBanana has no mod { $id }
gamebanana-trashed = { $name } ({ $id }) has been deleted from GameBanana
gamebanana-withheld = { $name } ({ $id }) has been withheld by GameBanana's moderators
gamebanana-private = { $name } ({ $id }) is private on GameBanana
gamebanana-other-game = { $name } ({ $id }) is a mod for { $other }, not { $game }
gamebanana-no-files = { $name } has no files on GameBanana
gamebanana-only-elsewhere = { $name } has no files on GameBanana, only a link to { $url }; add that link instead
gamebanana-no-matching-file = { $name } has no file like `{ $line }` any more
gamebanana-no-version = { $name } has no version { $version } on GameBanana, which only keeps the files its author hasn't archived
gamebanana-file-gone = file { $file } of GameBanana mod { $id } has been archived or removed; update the mod to get its current file
gamebanana-flagged = GameBanana's virus scan flagged { $file } ({ $result }), so patchwork won't install it
gamebanana-rate-limited = GameBanana says too many requests have been made; try again in a minute
gamebanana-api-error = GameBanana said: { $message }
# A dependency that GameBanana has as a tool or a work in progress
# ($kind is "tool" or "wip"), not as a mod.
gamebanana-not-a-mod = { $kind ->
    [tool] It's a tool on GameBanana, not a mod, so patchwork can't install it; get it from its page.
    [wip] It's a work in progress on GameBanana, not a mod, so patchwork can't install it; get it from its page.
   *[other] It's on GameBanana, but not as a mod, so patchwork can't install it; get it from its page.
}

## ficsit.app (Satisfactory)

ficsit-unexpected = ficsit.app sent something unexpected: { $error }
ficsit-failed = ficsit.app couldn't answer: { $error }
ficsit-no-mod = there's no mod `{ $id }` on ficsit.app
ficsit-no-version = { $name } has no version { $version } on ficsit.app
ficsit-no-versions = { $name } has no versions on ficsit.app
# $target is one of ficsit.app's targets: Windows, WindowsServer or LinuxServer
ficsit-no-target = { $name } { $version } has no file for { $target }
ficsit-no-target-any = { $name } has no file for { $target } in any version
# $build is the game's build number, like 520140; $builds is what the newest version is for, like ">=528000"
ficsit-no-fit = { $name } has no version for { $game } build { $build } (its newest, { $newest }, is for builds { $builds })

## ModLinks (Hollow Knight)

modlinks-no-platform-file = { $name } has no file for { $platform }, only for { $platforms }
modlinks-bad-xml = the catalog isn't valid XML: { $error }
modlinks-not-for-game = { $game } has no ModLinks catalog (`[sources.modlinks] mods`)
modlinks-no-api = { $game } has no modding API catalog
modlinks-api-empty = the modding API's catalog is empty
modlinks-no-mod = there's no mod `{ $id }` in the ModLinks catalog
modlinks-newest-only = the ModLinks catalog only has the newest version of { $name }, { $newest }, not { $version }

## Nexus Mods

nexus-not-for-game = { $game } isn't on Nexus (no [sources.nexus] in its definition)
nexus-bad-id = `{ $id }` should be a numeric Nexus mod id, maybe with `/<file name>` after it
nexus-bad-file-id = `{ $file }` in `{ $id }` should be @<file id>
# A file to pick from a mod. $wildcard is "true" when $pattern has a * in
# it, which stands for the parts that change from one version to the next.
nexus-file = { $wildcard ->
    [true] updates pick files named { $pattern }
   *[false] updates pick files named exactly { $pattern }
}
nexus-file-version = { $wildcard ->
    [true] version { $version }; updates pick files named { $pattern }
   *[false] version { $version }; updates pick files named exactly { $pattern }
}
nexus-no-named-file = nexus:{ $id } has no file named like `{ $pattern }`; its files are { $names }
nexus-no-file = nexus:{ $id }: there's no file { $file }
nexus-no-version = nexus:{ $id } has no file with version { $version }
nexus-no-files = nexus:{ $id } has no downloadable files
nexus-key-refused = Nexus doesn't accept this API key
nexus-signed-in-premium = Signed in as { $user } (Premium)
nexus-signed-in = Signed in as { $user }; without Premium, downloads start on the mod's page
nexus-other-game = { $url } is a mod for { $game }, not { $expected }
nexus-needs-key = source `nexus`: Nexus needs an API key; add one in Settings, or with `patchwork config set nexus.api_key <key>` (get one from https://www.nexusmods.com/settings/api-keys)
nexus-needs-key-title = Nexus needs an API key
nexus-needs-key-detail = Nexus Mods only lets patchwork look up and download mods with your personal API key. Copy it from https://www.nexusmods.com/settings/api-keys (at the bottom, under Personal API Key) and paste it into Settings, under Nexus Mods.
nexus-no-link = Nexus gave no download links for { $id }
nexus-search-failed = search failed: { $error }
nexus-search-empty = search returned nothing

## Modrinth

modrinth-not-for-game = { $game } isn't on Modrinth (no [sources.modrinth] in its definition)
modrinth-no-files = version { $version } of { $name } has no files
# Search filters: whether a mod is for the game's client, its server or both.
modrinth-side-client = Client-side
modrinth-side-server = Server-side
modrinth-side-both = Client and server
# $axis is the game's name for its versions, like "Minecraft version".
modrinth-pick-version = source `modrinth`: pick the profile's { $axis } first, so the right files can be found
modrinth-pick-version-title = Pick a { $axis } first
modrinth-pick-version-detail = Modrinth has files for each { $axis }, so there's no telling which of a mod's files to use until the profile says which { $axis } it's for. Pick one in the profile's settings.
modrinth-no-version = { $name } has no version { $version }
# $what is what the profile's set up for, like "Minecraft 1.21.1 with Fabric".
modrinth-no-fit = { $name } has no version for { $what }
# A dependency its page says is required, which isn't made for the
# profile's loader at all, so it was taken as a mistake and not installed
modrinth-other-loader = Its page says it's required, but it isn't made for { $loader }, so it was left out
modrinth-no-project = there's no project `{ $id }`

## CurseForge

curseforge-not-for-game = { $game } isn't on CurseForge (no [sources.curseforge] in its definition)
curseforge-needs-key = source `curseforge`: CurseForge needs an API key; add one in Settings, or with `patchwork config set curseforge.api_key <key>` (apply for one at https://console.curseforge.com)
curseforge-needs-key-title = CurseForge needs an API key
curseforge-needs-key-detail = CurseForge only lets apps look up and download mods with an API key, and patchwork doesn't have one of its own yet. Apply for one at https://console.curseforge.com and paste it into Settings, under CurseForge.
curseforge-key-refused = CurseForge doesn't accept this API key
curseforge-key-refused-title = CurseForge doesn't accept your API key
curseforge-key-refused-detail = CurseForge turned down the API key in Settings. Check it was copied whole, or make a new one at https://console.curseforge.com.
curseforge-key-accepted = CurseForge accepts this API key
curseforge-no-mod = there's no mod `{ $id }` on CurseForge for { $game }
curseforge-other-game = { $url } is a mod for { $game }, not { $expected }
curseforge-no-version = { $name } has no file { $version }
# $what is what the profile's set up for, like "Minecraft 1.21.1 with Fabric".
curseforge-no-fit = { $name } has no file for { $what }
# $axis is the game's name for its versions, like "Minecraft version".
curseforge-pick-version = source `curseforge`: pick the profile's { $axis } first, so the right files can be found
curseforge-pick-version-title = Pick a { $axis } first
curseforge-pick-version-detail = CurseForge has files for each { $axis }, so there's no telling which of a mod's files to use until the profile says which { $axis } it's for. Pick one in the profile's settings.
curseforge-is-pack = { $name } is a modpack, which starts a profile of its own: import it from New profile instead of adding it

## Thunderstore

thunderstore-not-for-game = { $game } isn't on Thunderstore (no [sources.thunderstore] in its definition)
thunderstore-not-listed = { $id } isn't listed in the { $community } community
thunderstore-other-community = { $url } is in the { $community } community, not { $expected }
thunderstore-no-category = { $community } has no category `{ $category }`
thunderstore-bad-id = `{ $id }` should look like `Namespace-Name`
# Saved in the lockfile as data and worded when it's shown: a dependency
# the mod lists that isn't in the game's community
thunderstore-unlisted = The mod lists it, but it isn't in the { $community } community, so the game may already have it under another name.

## BeatMods assets (Beat Saber)

# BeatMods' kinds of assets, plural, as search categories
beatmods-asset-saber-saber = Sabers
beatmods-asset-saber-whacker = Whackers
beatmods-asset-avatar-avatar = Avatars
beatmods-asset-platform-plat = Platforms
beatmods-asset-note-bloq = Notes
beatmods-asset-note-cyoob = Notes (Cyoob)
beatmods-asset-wall-pixie = Walls (Pixie)
beatmods-asset-wall-box = Walls (Box)
beatmods-asset-health-bar-energy = Health bars
beatmods-asset-sound-ogg = Sounds (OGG)
beatmods-asset-sound-mp3 = Sounds (MP3)
beatmods-asset-banner-png = Banners
beatmods-asset-chroma-environment-dat = Chroma environments
beatmods-asset-camera2-config-json = Camera2 configs
beatmods-asset-counters-plus-config-json = Counters+ configs
beatmods-asset-hitscorevisualizer-config-json = HitScoreVisualizer configs
beatmods-assets-not-for-game = { $game } has no BeatMods game (`[sources.beatmods-assets] game`)
beatmods-asset-bad-id = `{ $id }` isn't a BeatMods asset; they go by number, as in links to them
beatmods-no-asset = there's no asset { $number } on BeatMods
beatmods-asset-no-link = asset { $id } has no download link
beatmods-asset-bad-link = asset { $id }'s download link `{ $link }` isn't one: { $error }
beatmods-asset-not-a-link = asset { $id }'s download link isn't one
beatmods-asset-other-game = { $name } is a BeatMods asset for another game ({ $game })
# $status is BeatMods' word for it, like "pending"
beatmods-asset-unverified = { $name } isn't verified on BeatMods (it's { $status })
# $kind is one of the kinds above
beatmods-asset-unsupported = { $name } is one of BeatMods' { LOWER($kind) }, which patchwork can't install for { $game } yet
beatmods-asset-no-versions = { $name } has no version { $version }: BeatMods' assets don't have versions

## BeatMods (Beat Saber)

beatmods-not-for-game = { $game } has no BeatMods game (`[sources.beatmods] game`)
beatmods-unexpected = BeatMods sent something unexpected for { $url }: { $error }
beatmods-no-mod = there's no mod `{ $id }` on BeatMods
beatmods-no-version = { $name } has no version { $version } on BeatMods
beatmods-no-versions = { $name } has no versions
# $version is the game's version, like "1.46.0"
beatmods-no-fit = { $name } has no version for { $game } { $version } yet
beatmods-no-fit-newest = { $name } has no version for { $game } { $version } yet (its newest is { $newest })
# $versions are the game versions its newest version is for
beatmods-no-fit-newest-for = { $name } has no version for { $game } { $version } yet (its newest, { $newest }, is for { $versions })
beatmods-no-mods = { $game } { $version } has no mods on BeatMods yet
beatmods-no-mods-title = No mods for { $game } { $version } yet
# $best is the newest game version most mods are for, which Steam can switch to
beatmods-no-mods-switch = { $game } { $version } has no mods on BeatMods yet; switch to { $best }, the newest version most mods are for, under Betas in the game's properties in Steam
beatmods-no-mods-switch-detail = { $game }'s mods only work on the game version they're made for, so after an update it takes a while for them to catch up, and BeatMods doesn't have any for { $version } yet. To use mods now, switch to { $best }, the newest version most of them are for ({ $count } mods): in Steam, open { $game }'s Properties, pick { $best } under Betas, and try again once it's downloaded. Steam won't update the game while it's on that branch. Otherwise, wait for mods for { $version } to come out and try again then.
beatmods-no-mods-detail = { $game }'s mods only work on the game version they're made for, so after an update it takes a while for them to catch up, and BeatMods doesn't have any for { $version } yet. Wait for them to come out, or pick an older version under Betas in { $game }'s Properties in Steam, and try again.
beatmods-missing-dependency = { $name } needs BeatMods' mod number { $number }, which couldn't be found

## BeatSaver (Beat Saber maps)

beatsaver-unexpected = BeatSaver sent something unexpected for { $url }: { $error }
beatsaver-bad-id = `{ $id }` isn't a BeatSaver map; they go by their key, like 25f in `!bsr 25f`
beatsaver-no-map = there's no map { $key } on BeatSaver
beatsaver-unpublished = { $name } ({ $key }) isn't published on BeatSaver, so only its mapper's testers can play it
beatsaver-no-versions = { $name } has no version { $version }: BeatSaver's maps only have the one their mapper last published
# Saved in the lockfile as data and worded when it's shown: a feature a
# map's difficulties use ($feature: ne, me, vivify, chroma or cinema, named
# $name). $which is "only" (its one difficulty uses it), "all" (all
# $total of them do) or "some" ($using of them do).
beatsaver-uses = { $which ->
        [only] Its difficulty uses
        [all] All its difficulties use
       *[some] { $using ->
            [one] { $using } of its { $total } difficulties uses
           *[other] { $using } of its { $total } difficulties use
        }
    } { $name }, which { $feature ->
        [ne] moves notes and walls
        [me] places notes off the grid
        [vivify] adds custom models and effects
        [chroma] colors its lights, notes and walls
       *[cinema] plays a video behind it
    }.
# BeatSaver's tags, as search categories: its styles, then its genres
beatsaver-tag-accuracy = Accuracy
beatsaver-tag-balanced = Balanced
beatsaver-tag-challenge = Challenge
beatsaver-tag-dance-style = Dance
beatsaver-tag-fitness = Fitness
beatsaver-tag-speed = Speed
beatsaver-tag-tech = Tech
beatsaver-tag-poodle = Poodle
beatsaver-tag-alternative = Alternative
beatsaver-tag-ambient = Ambient
beatsaver-tag-anime = Anime
beatsaver-tag-classical-orchestral = Classical & orchestral
beatsaver-tag-comedy-meme = Comedy & meme
beatsaver-tag-dance = Dance music
beatsaver-tag-drum-and-bass = Drum and bass
beatsaver-tag-dubstep = Dubstep
beatsaver-tag-electronic = Electronic
beatsaver-tag-folk-acoustic = Folk & acoustic
beatsaver-tag-funk-disco = Funk & disco
beatsaver-tag-hardcore = Hardcore
beatsaver-tag-hip-hop-rap = Hip hop & rap
beatsaver-tag-holiday = Holiday
beatsaver-tag-house = House
beatsaver-tag-indie = Indie
beatsaver-tag-instrumental = Instrumental
beatsaver-tag-j-pop = J-pop
beatsaver-tag-j-rock = J-rock
beatsaver-tag-jazz = Jazz
beatsaver-tag-k-pop = K-pop
beatsaver-tag-kids-family = Kids & family
beatsaver-tag-metal = Metal
beatsaver-tag-nightcore = Nightcore
beatsaver-tag-pop = Pop
beatsaver-tag-punk = Punk
beatsaver-tag-rb = R&B
beatsaver-tag-rock = Rock
beatsaver-tag-soul = Soul
beatsaver-tag-speedcore = Speedcore
beatsaver-tag-swing = Swing
beatsaver-tag-techno = Techno
beatsaver-tag-trance = Trance
beatsaver-tag-tv-movie-soundtrack = TV & film soundtracks
beatsaver-tag-video-game-soundtrack = Video game soundtracks
beatsaver-tag-vocaloid = Vocaloid

## The orders search results can be sorted in

sort-relevance = Relevance
sort-downloads = Most downloaded
sort-popular = Popular
sort-popular-today = Popular today
sort-updated = Last updated
sort-newest = Newest
sort-latest = Latest
sort-rating = Top rated
sort-follows = Most followed
sort-endorsements = Most endorsed
sort-name = Name

## Sources' names and settings. Sites go by their own names.

beatmods-assets-name = BeatMods assets
github-token = Access token
github-token-help = Optional. GitHub allows 60 requests an hour without one, and 5000 with one. A fine-grained token with no permissions is enough.
nexus-api-key = API key
nexus-api-key-help = Needed for anything but searching. Only Premium accounts can download through it; without Premium, downloads start on the mod's page.
curseforge-api-key = API key
curseforge-api-key-help = CurseForge answers nothing without one, and patchwork doesn't come with its own yet. Apply for one in the CurseForge console.
modio-api-key = API key
modio-api-key-help = mod.io answers nothing without one. Make a read-only key under API Access.
modio-access-token = Access token
modio-access-token-help = Needed instead of an API key for games that only let signed-in players download, like Deep Rock Galactic. Make a read-only OAuth token under API Access.

## What a game added by hand gives a source (Add a game)

thunderstore-community = Thunderstore community
thunderstore-community-help = The part after thunderstore.io/c/ in the game's address, like lethal-company.
nexus-game-domain = Nexus Mods game
nexus-game-domain-help = The part after nexusmods.com/ in the game's address, like skyrimspecialedition.
modio-game = mod.io game
modio-game-help = The part after mod.io/g/ in the game's address, like drg.
gamebanana-game = GameBanana game number
gamebanana-game-help = The number in the game's address, like 6460 for gamebanana.com/games/6460.
