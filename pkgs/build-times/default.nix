{ lib, rustPlatform }:
rustPlatform.buildRustPackage {
  pname = "build-times";
  version = "2.1.0";
  src = ./source;
  cargoLock.lockFile = ./source/Cargo.lock;
  cargoTestFlags = [ "--all-targets" ];
  meta = {
    description = "Chart and analyse NixOS build and activation durations in the terminal";
    mainProgram = "build-times";
    platforms = lib.platforms.linux;
  };
}
