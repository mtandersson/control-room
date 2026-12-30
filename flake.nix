{
  description = "Control Room development environment";
  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-26.11";
  outputs = { nixpkgs, ... }: {
    devShells = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" "aarch64-darwin" "x86_64-darwin" ] (
      system:
      let pkgs = nixpkgs.legacyPackages.${system};
      in {
        default = pkgs.mkShell {
          packages = (with pkgs.rustPackages_1_100; [ cargo rustc clippy rustfmt ])
            ++ (with pkgs; [ nodejs_24 pkg-config curl just watchexec ]);
        };
      }
    );
  };
}
