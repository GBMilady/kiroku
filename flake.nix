{
  description = "Kiroku (記録) — Local-first, multi-lineage 3-tier autobiographical memory engine, shared local daemon & MCP server for AI coding agents";

  inputs = {
    nixpkgs.url = "github:NixOS/nixpkgs/nixpkgs-unstable";
  };

  outputs = { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "aarch64-darwin"
        "x86_64-darwin"
      ];
      forAllSystems = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = forAllSystems (pkgs:
        let
          cargoToml = builtins.fromTOML (builtins.readFile ./rust/Cargo.toml);
          kiroku = pkgs.rustPlatform.buildRustPackage {
            pname = "kiroku";
            version = cargoToml.package.version;
            src = ./.;
            sourceRoot = "source/rust";

            cargoLock = {
              lockFile = ./rust/Cargo.lock;
            };

            nativeBuildInputs = with pkgs; [ pkg-config ];
            buildInputs = pkgs.lib.optionals pkgs.stdenv.isDarwin (with pkgs.darwin.apple_sdk.frameworks; [
              Security
              SystemConfiguration
            ]);

            # Integration tests spin up local sockets/daemons and are verified in CI.
            doCheck = false;

            meta = with pkgs.lib; {
              description = cargoToml.package.description;
              homepage = "https://github.com/GBMilady/kiroku";
              license = with licenses; [ mit asl20 ];
              mainProgram = "kiroku";
              platforms = platforms.unix;
            };
          };
        in
        {
          inherit kiroku;
          default = kiroku;
        }
      );

      apps = forAllSystems (pkgs: {
        default = {
          type = "app";
          program = "${self.packages.${pkgs.system}.kiroku}/bin/kiroku";
        };
      });
    };
}
