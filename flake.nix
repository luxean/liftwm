{
  description = "Lift, a context-based tiling window manager for River";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-26.11";

  outputs =
    { self, nixpkgs }:
    let
      forLinux = nixpkgs.lib.genAttrs [
        "x86_64-linux"
        "aarch64-linux"
      ];
    in
    {
      packages = forLinux (
        system:
        let
          pkgs = nixpkgs.legacyPackages.${system};
          lift = pkgs.callPackage ./package.nix { };
        in
        {
          inherit lift;
          default = lift;
        }
      );

      checks = forLinux (system: {
        inherit (self.packages.${system}) lift;
      });

      apps = forLinux (
        system:
        let
          lift = {
            type = "app";
            program = "${self.packages.${system}.lift}/bin/lift-session";
            meta.description = "Start a River session managed by Lift";
          };
        in
        {
          inherit lift;
          default = lift;
        }
      );

      nixosModules.default =
        { pkgs, ... }:
        let
          lift = self.packages.${pkgs.stdenv.hostPlatform.system}.lift;
        in
        {
          environment.systemPackages = [ lift ];
          services.displayManager.sessionPackages = [ lift ];
        };
    };
}
