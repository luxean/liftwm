{
  description = "LiftWM, a context-based tiling window manager for River";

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
          liftwm = pkgs.callPackage ./package.nix { };
        in
        {
          inherit liftwm;
          default = liftwm;
        }
      );

      checks = forLinux (system: {
        inherit (self.packages.${system}) liftwm;
      });

      apps = forLinux (system: {
        default = {
          type = "app";
          program = "${self.packages.${system}.liftwm}/bin/liftwm-session";
          meta.description = "Start a River session managed by LiftWM";
        };
      });

      nixosModules.default =
        { pkgs, ... }:
        let
          liftwm = self.packages.${pkgs.stdenv.hostPlatform.system}.liftwm;
        in
        {
          environment.systemPackages = [ liftwm ];
          services.displayManager.sessionPackages = [ liftwm ];
        };
    };
}
