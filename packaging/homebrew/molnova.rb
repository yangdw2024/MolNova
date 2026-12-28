class Molnova < Formula
  desc "Native Rust GPU-accelerated molecular, trajectory, and volumetric desktop visualizer"
  homepage "https://github.com/yangdw2024/MolNova"
  url "https://github.com/yangdw2024/MolNova/archive/refs/tags/v4.3.5.tar.gz"
  license "MIT"
  head "https://github.com/yangdw2024/MolNova.git", branch: "master"

  depends_on "rust" => :build

  def install
    system "cargo", "install", *std_cargo_args(path: "crates/molnova-app")
  end

  test do
    assert_match "MolNova v#{version}", shell_output("#{bin}/molnova --help")
    cap = shell_output("#{bin}/molnova --capabilities-json -")
    assert_match "molnova.scene.v1", cap
  end
end
