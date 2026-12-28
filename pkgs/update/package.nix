{ lib, rustPlatform }:

let
  cargo = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package;
in
rustPlatform.buildRustPackage {
  pname = cargo.name;
  inherit (cargo) version;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./UNICODE-LICENSE
      ./src
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;

  postInstall = ''
    install -Dm644 UNICODE-LICENSE "$out/share/licenses/update/UNICODE-LICENSE"
  '';

  meta = {
    inherit (cargo) description;
    mainProgram = "update";
    platforms = lib.platforms.linux;
  };
}
