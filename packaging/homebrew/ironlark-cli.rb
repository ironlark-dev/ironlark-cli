class IronlarkCli < Formula
  desc "Ironlark command-line tool"
  homepage "https://docs.ironlark.net/start/cli/"
  license "Apache-2.0"

  on_macos do
    on_arm do
      url "https://github.com/ironlark-dev/ironlark-cli/releases/download/v@VERSION@/ironlark-cli-@VERSION@-aarch64-apple-darwin.tar.gz"
      sha256 "@SHA256_MACOS_AARCH64@"
    end
    on_intel do
      url "https://github.com/ironlark-dev/ironlark-cli/releases/download/v@VERSION@/ironlark-cli-@VERSION@-x86_64-apple-darwin.tar.gz"
      sha256 "@SHA256_MACOS_X86_64@"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/ironlark-dev/ironlark-cli/releases/download/v@VERSION@/ironlark-cli-@VERSION@-aarch64-unknown-linux-musl.tar.gz"
      sha256 "@SHA256_LINUX_AARCH64@"
    end
    on_intel do
      url "https://github.com/ironlark-dev/ironlark-cli/releases/download/v@VERSION@/ironlark-cli-@VERSION@-x86_64-unknown-linux-musl.tar.gz"
      sha256 "@SHA256_LINUX_X86_64@"
    end
  end

  def install
    bin.install "ironlark-cli"
    generate_completions_from_executable(bin/"ironlark-cli", "self", "completion", shells: [:bash, :zsh, :fish])
    system bin/"ironlark-cli", "self", "manual", man1
  end

  test do
    assert_match "ironlark-cli #{version}", shell_output("#{bin}/ironlark-cli --version")
  end
end
