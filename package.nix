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
    wrapProgram "$out/bin/lift" \
      --run 'if [[ -t 0 && -z $WAYLAND_DISPLAY && -z $WAYLAND_SOCKET && -z $DISPLAY ]]; then exec ${placeholder "out"}/bin/lift-session "$@"; fi' \
      --suffix PATH : ${runtimePath}
    makeWrapper ${lib.getExe river} "$out/bin/lift-session" \
      --add-flag -c --add-flag "exec $out/bin/lift"

    install -Dm644 examples/init.lua "$out/share/lift/init.lua"
    mkdir -p "$out/share/wayland-sessions"
    cat > "$out/share/wayland-sessions/lift.desktop" <<EOF
    [Desktop Entry]
    Name=Lift
    Comment=River with the Lift window manager
    Exec=$out/bin/lift-session
    Type=Application
    DesktopNames=river;
    EOF
  '';

  passthru.providedSessions = [ "lift" ];
  meta = {
    inherit (manifest) description;
    mainProgram = "lift";
    platforms = lib.platforms.linux;
  };
}
