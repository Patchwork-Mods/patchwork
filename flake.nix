{
  description = "A Nix-flake-based Rust development environment";

  inputs = {
    nixpkgs.url = "https://flakehub.com/f/NixOS/nixpkgs/0.1"; # unstable Nixpkgs
    fenix = {
      url = "https://flakehub.com/f/nix-community/fenix/0.1";
      inputs.nixpkgs.follows = "nixpkgs";
    };
  };

  outputs =
    { self, ... }@inputs:

    let
      supportedSystems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
      ];
      forEachSupportedSystem =
        f:
        inputs.nixpkgs.lib.genAttrs supportedSystems (
          system:
          f {
            inherit system;
            pkgs = import inputs.nixpkgs {
              inherit system;
              overlays = [
                inputs.self.overlays.default
              ];
            };
          }
        );
    in
    {
      overlays.default = final: prev: {
        rustToolchain =
          with inputs.fenix.packages.${prev.stdenv.hostPlatform.system};
          combine (
            with stable;
            [
              clippy
              rustc
              cargo
              rustfmt
              rust-src
              # For WASM extensions (wasm/, built by patchwork-wasm's tests).
              targets.wasm32-wasip2.stable.rust-std
            ]
          );
        # The oldest Rust patchwork builds with (rust-version in Cargo.toml),
        # for `just msrv`. Bump the channel and its hash with rust-version: put
        # any hash, and the build error says the right one.
        rustMsrv =
          (inputs.fenix.packages.${prev.stdenv.hostPlatform.system}.toolchainOf {
            channel = "1.95.0";
            sha256 = "sha256-gh/xTkxKHL4eiRXzWv8KP7vfjSk61Iq48x47BEDFgfk=";
          }).minimalToolchain;
        # dist at the version release.yml installs (cargo-dist-version in
        # dist-workspace.toml), for `just release-plan`: dist won't plan a
        # workspace set up for another version. Bump the three with it.
        cargo-dist = prev.cargo-dist.overrideAttrs (
          final: old: {
            version = "0.33.0";
            src = prev.fetchFromGitHub {
              owner = "axodotdev";
              repo = "cargo-dist";
              tag = "v0.33.0";
              hash = "sha256-Q46HGVJ9pPVptiW6TdAgVBc0CHUIYefZ3eV361r4+1Q=";
            };
            cargoDeps = prev.rustPlatform.fetchCargoVendor {
              inherit (final) src;
              hash = "sha256-F3UER8KXlxeLtWJoIojPGFU6A+zG8fXbouyhIF19jwg=";
            };
            # Its tests want the network, and take a while.
            doCheck = false;
          }
        );
      };

      packages = forEachSupportedSystem (
        { pkgs, ... }:
        rec {
          # The app and CLI; see packaging/nix/package.nix.
          patchwork = pkgs.callPackage ./packaging/nix/package.nix { };
          default = patchwork;
          # `just msrv` runs `cargo check` with this.
          msrv-toolchain = pkgs.rustMsrv;
        }
      );

      devShells = forEachSupportedSystem (
        { pkgs, system }:
        {
          default = pkgs.mkShell {
            packages =
              with pkgs;
              [
                rustToolchain
                openssl
                pkg-config
                cargo-deny
                cargo-edit
                cargo-watch
                rust-analyzer
                cargo-dist
                # `cargo tauri`, for bundling the app and its updater signing key.
                cargo-tauri
                # `just` and what its recipes run (see the justfile).
                just
                cargo-about
                nodejs
                jq
                self.formatter.${system}
              ]
              # For the Tauri GUI (patchwork-gui).
              ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux [
                webkitgtk_4_1
                gtk3
                libsoup_3
                glib-networking
                librsvg
                wayland
              ];

            env =
              let
                # What patchwork-gui loads at runtime: GTK/WebKit, the folder
                # picker's (rfd's xdg-portal backend) wayland, and libstdc++
                # for DirectXTex (HITMAN texture conversion).
                guiLibs = pkgs.lib.makeLibraryPath (
                  with pkgs;
                  [
                    webkitgtk_4_1
                    gtk3
                    libsoup_3
                    glib
                    cairo
                    pango
                    gdk-pixbuf
                    harfbuzz
                    atk
                    dbus
                    wayland
                    stdenv.cc.cc.lib
                  ]
                );
                gioModules = "${pkgs.glib-networking}/lib/gio/modules/";
              in
              {
                # Required by rust-analyzer
                RUST_SRC_PATH = "${pkgs.rustToolchain}/lib/rustlib/src/rust/library";
              }
              // pkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
                # So patchwork-gui can find GTK/WebKit at runtime, and TLS
                # works inside the webview.
                LD_LIBRARY_PATH = guiLibs;
                GIO_MODULE_DIR = gioModules;
                # The same, built into patchwork-gui (see its build.rs), so
                # it also runs outside this shell: when the browser starts
                # it for an nxm:// link, say.
                PATCHWORK_GUI_RPATH = guiLibs;
                PATCHWORK_GUI_GIO_MODULE_DIR = gioModules;
              };
          };
        }
        // pkgs.lib.optionalAttrs (system == "x86_64-linux") {
          # For building mintfixed's hook DLL for Deep Rock Galactic; see
          # crates/patchwork-drg/hook/build.sh.
          drg-hook =
            let
              fenix = inputs.fenix.packages.${system};
              mingw = pkgs.pkgsCross.mingwW64;
              cc = mingw.buildPackages.gcc;
            in
            pkgs.mkShell {
              packages = [
                (fenix.combine [
                  fenix.stable.cargo
                  fenix.stable.rustc
                  fenix.targets.x86_64-pc-windows-gnu.stable.rust-std
                ])
                cc
                pkgs.git
              ];
              env = {
                CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER = "${cc}/bin/${cc.targetPrefix}cc";
                CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUSTFLAGS = "-L ${mingw.windows.pthreads}/lib";
                CC_x86_64_pc_windows_gnu = "${cc}/bin/${cc.targetPrefix}cc";
                AR_x86_64_pc_windows_gnu = "${cc}/bin/${cc.targetPrefix}ar";
              };
            };
        }
      );

      formatter = forEachSupportedSystem ({ pkgs, ... }: pkgs.nixfmt);
    };
}
