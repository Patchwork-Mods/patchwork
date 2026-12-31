### The Celeste extension: installing Everest, the mod loader. "Everest",
### "Olympus" and "MiniInstaller" are names, so not translated.

everest-no-game = { $path } doesn't look like Celeste's folder: it has neither Celeste.exe nor Celeste.dll
everest-wine = Patchwork can only install Everest into the build of Celeste made for this system, not the Windows build run with Wine or Proton. Install Everest with Olympus or its own installer, or use the game's own build.
everest-no-build = Everest has no builds on its "{ $branch }" branch that Patchwork can install
everest-bad-list = couldn't read Everest's list of builds from { $url }: { $error }
everest-bad-version = "{ $version }" isn't a version of Everest; they're like 1.6722.0, or the build's number alone, 6722
everest-no-such-build = Everest has no build { $version }
everest-not-native = Everest { $version } is from before Everest moved to .NET, and Patchwork can only install its .NET builds. Pick a newer one.
# A note by a build in the list to pick from. $branch is its branch, a name
# (stable, beta or dev), and $newest is "yes" for the newest on the branch
# the game installs from, which a profile that picks none gets.
everest-build-note = { $newest ->
        [yes] { $branch }, newest
       *[no] { $branch }
    }
