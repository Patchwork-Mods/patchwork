# Syncing's text. See core.ftl for how these files work.

## Sharing and linking

sync-follower-cant-share = this machine only follows the profile, so it can't let others change it
sync-not-a-ticket = that isn't a sync ticket
sync-ticket-unreadable = the ticket for profile { $profile } can't be read
sync-nothing-arrived = { $seconds ->
    [one] nothing arrived from the other computer within a second; check that it's still sharing and try again
   *[other] nothing arrived from the other computer within { $seconds } seconds; check that it's still sharing and try again
}
sync-already-linked = this computer is already linked to others; unlink it first
sync-not-synced = that profile isn't synced
sync-not-linked = this computer isn't linked to any others
sync-name-too-long = a name can be at most { $max } characters
sync-name-control = a name can't have control characters
send-nothing = there are no settings to send
send-follower = you follow this profile, so settings you send go to whoever shares it, as a suggestion
send-suggest-writable = you can change this profile, so send settings to everyone on it or to one person rather than suggesting them

## Keeping profiles in step

sync-lock-failed = couldn't lock the profile: { $error }
# $page is where to download it from
sync-download-by-hand = `{ $name }` has to be downloaded by hand: { $page }
sync-no-one-has-it = no other machine is known to have it
sync-timed-out = timed out
sync-unreachable = couldn't get through
sync-personal-unreadable = personal mods from another computer can't be read
sync-set-unreadable = a shared folder from another computer can't be read
sync-file-list-unreadable = the file list for `{ $name }` can't be read
# in place of a mod's name, in the message above
sync-starting-files = the profile's starting files

## Removing people from a profile

sync-follower-cant-remove = this machine only follows the profile, so it can't remove anyone from it
sync-moved-elsewhere = the profile has moved somewhere this machine hasn't been told about yet
sync-remove-self = that's this computer; leave the profile instead
sync-no-one-to-remove = no one to remove
# $peer is another computer's id
sync-not-a-peer = { $peer } isn't syncing this profile
sync-move-failed = couldn't move profile { $profile } to its new document
