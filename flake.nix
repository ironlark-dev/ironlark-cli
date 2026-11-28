{
  description = "The Ironlark command-line tool";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs =
    { self, nixpkgs }:
    let
      systems = [
        "x86_64-linux"
        "aarch64-linux"
        "x86_64-darwin"
        "aarch64-darwin"
      ];
      each = f: nixpkgs.lib.genAttrs systems (system: f nixpkgs.legacyPackages.${system});
    in
    {
      packages = each (pkgs: {
        default = pkgs.rustPlatform.buildRustPackage {
          pname = "ironlark-cli";
          version = (builtins.fromTOML (builtins.readFile ./Cargo.toml)).package.version;
          src = self;
          cargoLock.lockFile = ./Cargo.lock;
          nativeBuildInputs = [ pkgs.installShellFiles ];
          checkFlags = [ "--skip=a_scaffolded_mod" ];
          postInstall = ''
            installShellCompletion --cmd ironlark-cli \
              --bash <($out/bin/ironlark-cli self completion bash) \
              --zsh <($out/bin/ironlark-cli self completion zsh) \
              --fish <($out/bin/ironlark-cli self completion fish)
            $out/bin/ironlark-cli self manual "$TMPDIR/man" > /dev/null
            installManPage "$TMPDIR"/man/*.1
          '';
          meta = {
            description = "The Ironlark command-line tool";
            homepage = "https://docs.ironlark.net/start/cli/";
            license = pkgs.lib.licenses.asl20;
            mainProgram = "ironlark-cli";
          };
        };
      });
    };
}
