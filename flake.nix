{
  description = "Control Room development environment";
  inputs.nixpkgs.url = "github:nixos/nixpkgs/nixos-26.11";
  inputs.rust-overlay.url = "github:oxalica/rust-overlay";
  inputs.rust-overlay.inputs.nixpkgs.follows = "nixpkgs";
  outputs = { nixpkgs, rust-overlay, ... }: {
    devShells = nixpkgs.lib.genAttrs [ "x86_64-linux" "aarch64-linux" "aarch64-darwin" "x86_64-darwin" ] (
      system:
      let
        pkgs = import nixpkgs { inherit system; overlays = [ rust-overlay.overlays.default ]; };
        rust = pkgs.rust-bin.stable."1.101.0".minimal.override { extensions = [ "clippy" "rustfmt" ]; };
      in {
        default = pkgs.mkShell {
          packages = [ rust ]
            ++ (with pkgs; [ nodejs_24 pkg-config curl just watchexec ]);
        };
      }
    );
  };
}
