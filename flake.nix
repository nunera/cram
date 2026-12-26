{
  description = "CRAM: study maps, spaced repetition and agent tutors";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
      ];
      forSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});

      cramFor =
        pkgs:
        let
          inherit (pkgs) lib;
          version = "0.1.1";
          pnpm = pkgs.pnpm_11;
          nodejs = pkgs.nodejs_22;
          fs = lib.fileset;

          # The UI's dependencies, fetched from web/pnpm-lock.yaml alone.
          webDeps = pkgs.fetchPnpmDeps {
            pname = "cram-web";
            inherit version pnpm;
            src = fs.toSource {
              root = ./web;
              fileset = fs.unions [
                ./web/package.json
                ./web/pnpm-lock.yaml
              ];
            };
            fetcherVersion = 4;
            hash = "sha256-lPEPPGqJODt5f/lnlVdLs2AT5A61/vsdDEYO6o7LG1A=";
          };

          src = fs.toSource {
            root = ./.;
            fileset = fs.difference
              (fs.unions [
                ./Cargo.toml
                ./Cargo.lock
                ./rustfmt.toml
                ./crates
                ./xtask
                ./apps/desktop/src-tauri
                ./web
              ])
              (fs.unions [
                (fs.maybeMissing ./web/node_modules)
                (fs.maybeMissing ./web/build)
                (fs.maybeMissing ./web/.svelte-kit)
                (fs.maybeMissing ./apps/desktop/src-tauri/gen)
                (fs.maybeMissing ./apps/desktop/src-tauri/binaries)
              ]);
          };

          # Builds web/ into web/build before cargo runs; cram-server embeds it.
          common = {
            inherit version src;
            cargoLock.lockFile = ./Cargo.lock;
            pnpmDeps = webDeps;
            pnpmRoot = "web";
            preBuild = ''
              pnpm --dir web build
            '';
          };

          # Heard speech (`POST /api/transcribe`, crates/cram-server/src/transcribe.rs): whisper.cpp and ffmpeg on the
          # server's PATH, after the user's own, so voice works in Firefox and the desktop app out of the box.
          speechPath = lib.makeBinPath [
            pkgs.whisper-cpp
            pkgs.ffmpeg-headless
          ];

          # PDF page maps and unit notes (crates/cram-server/src/pagemap.rs): poppler's pdftotext reads each page's
          # text, qpdf the PDF's own page labels.
          pdfPath = lib.makeBinPath [
            pkgs.poppler-utils
            pkgs.qpdf
          ];
        in
        rec {
          cram = pkgs.rustPlatform.buildRustPackage (
            common
            // {
              pname = "cram";
              nativeBuildInputs = [
                nodejs
                pnpm
                pkgs.pnpmConfigHook
                pkgs.pkg-config
                pkgs.makeWrapper
              ];
              # nixpkgs links libsqlite3-sys against its sqlite rather than rusqlite's bundled copy.
              buildInputs = [ pkgs.sqlite ];
              # The first-page picture tests render a real PDF with poppler's pdftoppm, which the server finds on PATH.
              nativeCheckInputs = [ pkgs.poppler-utils ];
              cargoBuildFlags = [ "-p" "cram-server" ];
              cargoTestFlags = [ "-p" "cram-server" "-p" "cram-core" ];
              postInstall = ''
                wrapProgram $out/bin/cram --suffix PATH : ${speechPath}:${pdfPath}
              '';
              meta = {
                description = "CRAM study app server with its web UI (http://127.0.0.1:7357)";
                homepage = "https://github.com/nunera/cram";
                mainProgram = "cram";
                platforms = systems;
              };
            }
          );

          # The Tauri app. omp comes from PATH: nixpkgs users install omp themselves.
          cram-desktop = pkgs.rustPlatform.buildRustPackage (
            common
            // {
              pname = "cram-desktop";
              nativeBuildInputs = [
                nodejs
                pnpm
                pkgs.pnpmConfigHook
                pkgs.cargo-tauri.hook
                pkgs.pkg-config
                pkgs.wrapGAppsHook3
              ];
              buildInputs = [
                pkgs.webkitgtk_4_1
                pkgs.glib-networking
                pkgs.openssl
                pkgs.sqlite
                # WebKitGTK records the mic through GStreamer (capture, opus, webm): New course's voice
                pkgs.gst_all_1.gst-plugins-base
                pkgs.gst_all_1.gst-plugins-good
              ];
              preFixup = ''
                gappsWrapperArgs+=(--suffix PATH : ${speechPath}:${pdfPath})
              '';
              buildAndTestSubdir = "apps/desktop/src-tauri";
              # web/ is built in preBuild; the bundler only makes the .deb tree the hook installs from.
              tauriBuildFlags = [
                "--config"
                ''{"build":{"beforeBuildCommand":null}}''
              ];
              doCheck = false;
              meta = {
                description = "CRAM desktop app: study maps, spaced repetition and agent tutors";
                homepage = "https://github.com/nunera/cram";
                mainProgram = "cram-desktop";
                platforms = systems;
              };
            }
          );

          devShell = pkgs.mkShell {
            packages = [
              pkgs.cargo
              pkgs.rustc
              pkgs.clippy
              pkgs.rustfmt
              pkgs.rust-analyzer
              pkgs.cargo-tauri
              nodejs
              pnpm
              pkgs.pkg-config
              pkgs.webkitgtk_4_1
              pkgs.openssl
              pkgs.poppler-utils
              pkgs.qpdf
            ];
            GIO_EXTRA_MODULES = "${pkgs.glib-networking}/lib/gio/modules";
            shellHook = ''
              export XDG_DATA_DIRS="${pkgs.gsettings-desktop-schemas}/share/gsettings-schemas/${pkgs.gsettings-desktop-schemas.name}:${pkgs.gtk3}/share/gsettings-schemas/${pkgs.gtk3.name}''${XDG_DATA_DIRS:+:$XDG_DATA_DIRS}"
            '';
          };
        };
    in
    {
      packages = forSystems (
        pkgs:
        let
          c = cramFor pkgs;
        in
        {
          inherit (c) cram cram-desktop;
          default = c.cram;
        }
      );

      apps = forSystems (
        pkgs:
        let
          p = self.packages.${pkgs.stdenv.hostPlatform.system};
        in
        {
          cram = {
            type = "app";
            program = nixpkgs.lib.getExe p.cram;
          };
          cram-desktop = {
            type = "app";
            program = nixpkgs.lib.getExe p.cram-desktop;
          };
          default = self.apps.${pkgs.stdenv.hostPlatform.system}.cram;
        }
      );

      devShells = forSystems (pkgs: {
        default = (cramFor pkgs).devShell;
      });
    };
}
