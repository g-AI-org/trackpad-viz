class TrackpadViz < Formula
  desc "Simple GPU-accelerated multi-touch trackpad finger visualizer for Linux and macOS"
  homepage "https://github.com/g-AI-org/trackpad-viz"
  version "0.1.0"
  license "AGPL-3.0-only"

  on_macos do
    on_arm do
      url "https://github.com/g-AI-org/trackpad-viz/releases/download/v0.1.0/trackpad-viz-v0.1.0-aarch64-apple-darwin.tar.gz"
      sha256 "7abb4a7e0b491cc2f2a0ac3df0961b47f6bddbe4759d96527312eba5599ae718"
    end
    on_intel do
      url "https://github.com/g-AI-org/trackpad-viz/archive/refs/tags/v0.1.0.tar.gz"
      sha256 "6090301f03272b12b9a971f7ff6674722645e4991714bf771b210e000211fc4c"
      depends_on "rust" => :build
    end
  end

  on_linux do
    depends_on "mesa"
    depends_on "wayland"

    on_intel do
      url "https://github.com/g-AI-org/trackpad-viz/releases/download/v0.1.0/trackpad-viz-v0.1.0-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "34039db9c43f254743ad55445e77103ca3e5ed05695ad15a276ac2c91bb87cca"
    end
    on_arm do
      url "https://github.com/g-AI-org/trackpad-viz/archive/refs/tags/v0.1.0.tar.gz"
      sha256 "6090301f03272b12b9a971f7ff6674722645e4991714bf771b210e000211fc4c"
      depends_on "pkgconf" => :build
      depends_on "rust" => :build
    end
  end

  head do
    url "https://github.com/g-AI-org/trackpad-viz.git", branch: "main"
    depends_on "rust" => :build
    on_linux do
      depends_on "pkgconf" => :build
    end
  end

  def install
    if File.exist?("Cargo.toml")
      system "cargo", "install", *std_cargo_args
      (share/"applications").install "packaging/linux/trackpad-viz.desktop" if OS.linux?
    else
      bin.install "trackpad-viz"
      (share/"applications").install "trackpad-viz.desktop" if OS.linux? && File.exist?("trackpad-viz.desktop")
    end
  end

  test do
    assert_match "trackpad-viz", shell_output("#{bin}/trackpad-viz --help")
  end
end
