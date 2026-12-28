
{
  description = "NixOS development workstation - i3, fish, Java and Kotlin";

  inputs = {
    nixpkgs.url =
      "https://channels.nixos.org/nixos-26.11/nixexprs.tar.zst";

    # Keep these workstation apps current independently of the NixOS release.
    nixpkgs-toolbox.url =
      "github:NixOS/nixpkgs/nixos-unstable-small";

    home-manager = {
      url = "github:nix-community/home-manager/release-26.11";
      inputs.nixpkgs.follows = "nixpkgs";
    };
    flake-utils.url =
      "git+https://github.com/numtide/flake-utils?ref=main&shallow=1";

    elio = {
      url =
        "git+https://github.com/elio-fm/elio?ref=main&shallow=1";

      inputs.nixpkgs.url =
        "https://channels.nixos.org/nixpkgs-unstable/nixexprs.tar.zst";
    };

    bookokrat = {
      url =
        "git+https://github.com/bugzmanov/bookokrat?ref=main&shallow=1";

      inputs.nixpkgs.follows = "nixpkgs";
      inputs.flake-utils.follows = "flake-utils";
    };
  };

  outputs = inputs@{ nixpkgs, home-manager, ... }:
    let
      system = "x86_64-linux";

      pkgs = import nixpkgs {
        inherit system;
        config.allowUnfree = true;
      };
    in
    {
      nixosConfigurations.workstation =
        nixpkgs.lib.nixosSystem {
          specialArgs = {
            inherit inputs;
          };

          modules = [
            {
              nixpkgs.hostPlatform = system;

              nixpkgs.overlays = [
                (final: prev:
                  let
                    unstable = import inputs.nixpkgs-toolbox {
                      inherit system;
                      config.allowUnfree = true;
                    };
                    ideaVersion = "2026.3.2";
                  in {
                    inherit (unstable) codex;

                    # Use the verified JetBrains archive until Nixpkgs catches up.
                    intellij-idea =
                      if prev.lib.versionOlder unstable.intellij-idea.version ideaVersion then
                        unstable.intellij-idea.overrideAttrs {
                          version = ideaVersion;
                          buildNumber = "263.9005.84";
                          src = unstable.fetchurl {
                            url = "https://download.jetbrains.com/idea/idea-${ideaVersion}.tar.gz";
                            hash = "sha256-wZRhZZ3AfsWBy05DuK0YSaQkK9kLV0OVGHdIzB6HkHA=";
                          };
                        }
                      else
                        unstable.intellij-idea;
                  })
              ];
            }

            # Host configuration.
            ./hosts/asus-tuf/default.nix

            # Hardware configuration.
            ./hosts/asus-tuf/hardware-configuration.nix

            # Home Manager.
            home-manager.nixosModules.home-manager

            # VPN client.
            ./modules/services/v2rayn.nix

            # Network GUI
            ./modules/services/nmrs.nix

            {
              home-manager.useGlobalPkgs = true;
              home-manager.useUserPackages = true;
              home-manager.backupFileExtension = "hm-backup";

              home-manager.users.amirgm =
                import ./home/amirgm;
            }
          ];
        };

      packages.${system}.lv-systems = (import ./devshells/systems.nix { inherit pkgs; }).app;

      devShells.${system} = {
        systems = (import ./devshells/systems.nix { inherit pkgs; }).shell;
        java-kotlin =
          import ./devshells/java-kotlin.nix {
            inherit pkgs;
          };

        rust =
          import ./devshells/rust.nix {
            inherit pkgs;
          };

        c-cpp =
          import ./devshells/c-cpp.nix {
            inherit pkgs;
          };
      };
    };
}

