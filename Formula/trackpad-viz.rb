class TrackpadViz < Formula
  desc "Simple GPU-accelerated multi-touch trackpad finger visualizer for Linux and macOS"
  homepage "https://github.com/g-AI-org/trackpad-viz"
  url "https://github.com/g-AI-org/trackpad-viz/archive/refs/tags/v0.1.0.tar.gz"
  sha256 "6090301f03272b12b9a971f7ff6674722645e4991714bf771b210e000211fc4c"
  license "AGPL-3.0-only"
  head "https://github.com/g-AI-org/trackpad-viz.git", branch: "main"

  depends_on "rust" => :build

  on_linux do
    depends_on "pkgconf" => :build
    depends_on "mesa"
    depends_on "wayland"
  end

  def install
    system "cargo", "install", *std_cargo_args
    if OS.linux?
      (share/"applications").install "packaging/linux/trackpad-viz.desktop"
    end
  end

  test do
    assert_match "trackpad-viz", shell_output("#{bin}/trackpad-viz --help")
  end
end
