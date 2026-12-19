{
  lib,
  stdenvNoCC,
  makeWrapper,
  rustPlatform,
  python3,
  bash,
  coreutils,
  procps,
  systemd,
  findutils,
  jq,
  libnotify,
  fontconfig,
  power-profiles-daemon,
  glib,
  dconf,
  nautilus,
  gsettings-desktop-schemas,
  ffmpeg,
  imagemagick,
  file,
  wl-clipboard,
  fd,
  project-picker-tui,
  desktop-transcode,
}:
let
  media = rustPlatform.buildRustPackage {
    pname = "desktop-media";
    version = "1.0.0";
    src = ../dotfiles/desktop-tools/.local/share/desktop-media;
    cargoLock.lockFile = ../dotfiles/desktop-tools/.local/share/desktop-media/Cargo.lock;
  };
in
stdenvNoCC.mkDerivation {
  pname = "desktop-tools";
  version = "1.0.0";
  src = ../dotfiles/desktop-tools/.local/share/desktop-tools;
  nativeBuildInputs = [ makeWrapper ];
  dontBuild = true;
  installPhase = ''
    mkdir -p "$out/share/desktop-tools" "$out/bin"
    cp desktopctl.py desktopctl-entry.py desktop_process.py bar_config.py bar_catalog.py transcode.sh media-keys.sh "$out/share/desktop-tools/"
    makeWrapper ${project-picker-tui}/bin/project-picker-core "$out/bin/project-picker" \
      --prefix PATH : "${lib.makeBinPath [ project-picker-tui ]}:$out/bin"
    makeWrapper ${project-picker-tui}/bin/project-picker-core "$out/bin/project-picker-host" \
      --add-flags "--native-host"
    makeWrapper ${bash}/bin/bash "$out/bin/desktop-transcode" \
      --add-flags "$out/share/desktop-tools/transcode.sh" \
      --prefix PATH : ${
        lib.makeBinPath [
          bash
          desktop-transcode
          coreutils
          findutils
          ffmpeg
          imagemagick
          file
          wl-clipboard
          libnotify
          fd
        ]
      }:"$out/bin"
    makeWrapper ${python3}/bin/python3 "$out/bin/desktopctl" \
      --add-flags "$out/share/desktop-tools/desktopctl-entry.py" \
      --set-default XDG_DATA_DIRS /usr/local/share:/usr/share \
      --prefix XDG_DATA_DIRS : "${gsettings-desktop-schemas}/share/gsettings-schemas/${gsettings-desktop-schemas.name}" \
      --prefix XDG_DATA_DIRS : "${nautilus}/share/gsettings-schemas/${nautilus.name}" \
      --prefix PATH : ${
        lib.makeBinPath [
          bash
          coreutils
          procps
          systemd
          findutils
          jq
          libnotify
          fontconfig
          power-profiles-daemon
          imagemagick
          glib
          dconf
        ]
      } \
      --run "media=${media}/bin/desktop-media-native; source $out/share/desktop-tools/media-keys.sh"
    cp ${../dotfiles/bin/.local/bin/gamer-mode} "$out/share/desktop-tools/gamer-mode.py"
    makeWrapper ${python3}/bin/python3 "$out/bin/gamer-mode" \
      --add-flags "$out/share/desktop-tools/gamer-mode.py" \
      --prefix PATH : ${lib.makeBinPath [ systemd ]}
    # The store is read-only, so Python cannot cache bytecode at run time.
    # Hash-checked bytecode stays valid after the store resets timestamps.
    ${python3.interpreter} -m compileall -q --invalidation-mode checked-hash "$out/share/desktop-tools"
  '';
  meta = {
    description = "Independent portable Hyprland desktop utilities";
    mainProgram = "desktopctl";
    platforms = lib.platforms.linux;
  };
}
