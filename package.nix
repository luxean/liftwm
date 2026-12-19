{
  lib,
  rustPlatform,
  libxkbcommon,
  makeWrapper,
  river,
  foot,
  bash,
}:

let
  runtimePath = lib.makeBinPath [
    bash
    foot
  ];
  manifest = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package;
in
rustPlatform.buildRustPackage {
  pname = manifest.name;
  inherit (manifest) version;

  src = lib.fileset.toSource {
    root = ./.;
    fileset = lib.fileset.unions [
      ./Cargo.toml
      ./Cargo.lock
      ./examples
      ./protocols
      ./src
    ];
  };
  cargoLock.lockFile = ./Cargo.lock;

  nativeBuildInputs = [ makeWrapper ];
  buildInputs = [ libxkbcommon ];

  postInstall = ''
    wrapProgram "$out/bin/liftwm" \
      --suffix PATH : ${runtimePath}
    makeWrapper ${lib.getExe river} "$out/bin/liftwm-session" \
      --add-flag -c --add-flag "exec $out/bin/liftwm"

    install -Dm644 examples/init.lua "$out/share/liftwm/init.lua"
    mkdir -p "$out/share/wayland-sessions"
    cat > "$out/share/wayland-sessions/liftwm.desktop" <<EOF
    [Desktop Entry]
    Name=LiftWM
    Comment=River with the LiftWM window manager
    Exec=$out/bin/liftwm-session
    Type=Application
    DesktopNames=river;
    EOF
  '';

  passthru.providedSessions = [ "liftwm" ];
  meta = {
    inherit (manifest) description;
    mainProgram = "liftwm";
    platforms = lib.platforms.linux;
  };
}
