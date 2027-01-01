{
  lib,
  rustPlatform,
  pkg-config,
  wrapGAppsHook4,
  installShellFiles,
  git,
  gtk4,
  gtk4-layer-shell,
  pulseaudio,
  libpulseaudio,
  dbus,
  systemd,
  libnotify,
}:
rustPlatform.buildRustPackage {
  pname = "desktop-ring";
  version = "0.1.0";
  src = ../dotfiles/desktop-ring/.local/share/desktop-ring;
  cargoLock.lockFile = ../dotfiles/desktop-ring/.local/share/desktop-ring/Cargo.lock;
  nativeBuildInputs = [
    pkg-config
    wrapGAppsHook4
    installShellFiles
  ];
  buildInputs = [
    gtk4
    gtk4-layer-shell
    libpulseaudio
  ];
  nativeCheckInputs = [
    dbus
    git
    pulseaudio
  ];
  preCheck = "export TMPDIR=/tmp";
  cargoTestFlags = [ "--all-targets" ];
  postInstall = "installShellCompletion --zsh completions/_desktop-ring";
  # One compiled GApps wrapper also carries the PATH used for systemctl, notify-send and git.
  preFixup = ''
    gappsWrapperArgs+=(--prefix PATH : ${
      lib.makeBinPath [
        git
        systemd
        libnotify
      ]
    })
  '';
  meta = {
    description = "Hardware-aware displays and a universal Wayland pie menu";
    mainProgram = "desktop-ring";
    platforms = lib.platforms.linux;
    license = lib.licenses.mit;
  };
}
