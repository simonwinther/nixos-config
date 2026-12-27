{
  lib,
  rustPlatform,
  pkg-config,
  wrapGAppsHook4,
  gtk4,
}:
rustPlatform.buildRustPackage {
  pname = "plot";
  version = "2.0.0";
  src = ../dotfiles/plot/.local/share/plot;
  cargoLock.lockFile = ../dotfiles/plot/.local/share/plot/Cargo.lock;
  nativeBuildInputs = [
    pkg-config
    wrapGAppsHook4
  ];
  buildInputs = [ gtk4 ];
  preCheck = "export TMPDIR=/tmp";
  cargoTestFlags = [ "--all-targets" ];
  meta = {
    description = "Interactive graphs of functions, vectors and matrices";
    mainProgram = "plot-native";
    platforms = lib.platforms.linux;
  };
}
