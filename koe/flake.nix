{
  description = "koe: offline dictation, recording, and transcription for the desktop";

  # koe is a product line of its own. It carries this flake, its `Cargo.lock`,
  # and its checks so that a dependency move in the root workspace at the
  # repository root neither rebuilds nor gate-fails the desktop app, and the
  # reverse. The two flakes share no inputs on purpose: pinning nixpkgs twice
  # is the price of a build that one product's branch cannot break for the
  # other.
  inputs = {
    nixpkgs.url = "https://flakehub.com/f/NixOS/nixpkgs/0.1";
    flake-parts.url = "github:hercules-ci/flake-parts";
    flake-parts.inputs.nixpkgs-lib.follows = "nixpkgs";
    rust-overlay.url = "github:oxalica/rust-overlay";
    rust-overlay.inputs.nixpkgs.follows = "nixpkgs";
    crane.url = "github:ipetkov/crane";
    advisory-db.url = "github:rustsec/advisory-db";
    advisory-db.flake = false;
  };

  outputs =
    {
      flake-parts,
      ...
    }@inputs:
    flake-parts.lib.mkFlake { inherit inputs; } {
      perSystem =
        { system, ... }:
        let
          pkgs = import inputs.nixpkgs {
            inherit system;
            overlays = [ inputs.rust-overlay.overlays.default ];
          };

          # koe pins its own toolchain beside this file. The repository root's
          # pin belongs to the other products, whose crates build on an older
          # stable, and koe's 2024-edition crates need 1.100.
          rustToolchain = pkgs.rust-bin.fromRustupToolchainFile ./rust-toolchain.toml;
          craneLib = (inputs.crane.mkLib pkgs).overrideToolchain rustToolchain;

          # `commonCargoSources` keeps `*.rs`, `*.toml`, and `Cargo.lock` only,
          # so the files a build script reads by path have to be named: the
          # Swift shim and its header that `koe-transcribe-macos` compiles, and
          # the proptest corpus that `koe-capture-macos` replays.
          src = pkgs.lib.fileset.toSource {
            root = ./.;
            fileset = pkgs.lib.fileset.unions [
              (craneLib.fileset.commonCargoSources ./.)
              ./crates/koe-transcribe-macos/shim
              ./crates/koe-capture-macos/proptest-regressions
            ];
          };

          commonArgs = {
            inherit src;
            strictDeps = true;
            # `koe-transcribe-ggml` builds `transcribe.cpp` through cmake, and
            # `koe-record` compiles libopus the same way.
            nativeBuildInputs = [
              pkgs.cmake
              pkgs.pkg-config
            ];
          }
          // pkgs.lib.optionalAttrs pkgs.stdenv.hostPlatform.isLinux {
            # `koe-desktop` links a GPUI window, a tray icon, and the PulseAudio
            # backend. `koe-capture-linux` needs `libpulse`, and the GPUI stack
            # reads fontconfig and the X11/Wayland libraries through pkg-config.
            buildInputs = with pkgs; [
              dbus
              fontconfig
              freetype
              libglvnd
              libpulseaudio
              libx11
              libxcb
              libxcursor
              libxi
              libxkbcommon
              libxrandr
              mesa
              vulkan-loader
              wayland
            ];
          };

          cargoArtifacts = craneLib.buildDepsOnly commonArgs;
        in
        {
          packages.koe-desktop = craneLib.buildPackage (
            commonArgs
            // {
              inherit cargoArtifacts;
              pname = "koe-desktop";
              cargoExtraArgs = "-p koe-desktop";
              # `checks.test` runs the workspace tests, which include this app's.
              doCheck = false;
              meta = {
                description = "Menu bar and overlay desktop recorder for koe";
                mainProgram = "koe-desktop";
              };
            }
          );

          checks = {
            audit = craneLib.cargoAudit (
              commonArgs
              // {
                inherit (inputs) advisory-db;
              }
            );
            clippy = craneLib.cargoClippy (
              commonArgs
              // {
                inherit cargoArtifacts;
                cargoClippyExtraArgs = "--all-targets --all-features -- --deny warnings";
              }
            );
            deny = craneLib.cargoDeny commonArgs;
            fmt = craneLib.cargoFmt (
              commonArgs
              // {
                inherit cargoArtifacts;
              }
            );
            test = craneLib.cargoTest (
              commonArgs
              // {
                inherit cargoArtifacts;
                # `--workspace` covers every member, including the desktop app.
                # The proptest settings pin the seed and case count so a
                # property failure reproduces.
                cargoTestExtraArgs = "--workspace";
                PROPTEST_DISABLE_FAILURE_PERSISTENCE = "1";
                PROPTEST_RNG_SEED = "20261205";
                PROPTEST_CASES = "1024";
              }
            );
          };

          devShells.default = pkgs.mkShellNoCC {
            description = "koe: the desktop app's workspace, kache warm";
            packages =
              (with pkgs; [
                cargo-audit
                cargo-deny
                cmake
                kache
                pkg-config
              ])
              ++ pkgs.lib.optionals pkgs.stdenv.hostPlatform.isLinux (
                with pkgs;
                [
                  dbus
                  fontconfig
                  freetype
                  libglvnd
                  libpulseaudio
                  libx11
                  libxcb
                  libxcursor
                  libxi
                  libxkbcommon
                  libxrandr
                  mesa
                  vulkan-loader
                  wayland
                ]
              )
              ++ [ rustToolchain ];

            env = {
              CARGO_INCREMENTAL = "0";
              RUSTC_WRAPPER = "${pkgs.kache}/bin/kache";
            };

            shellHook = ''
              echo "devshell koe: the workspace under koe/"
            '';
          };
        };

      systems = [
        "aarch64-darwin"
        "aarch64-linux"
        "x86_64-linux"
      ];
    };
}
