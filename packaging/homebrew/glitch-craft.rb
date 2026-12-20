# Homebrew cask for a tap (github.com/w133y/homebrew-tap, as Casks/glitch-craft.rb):
#   brew install --cask w133y/tap/glitch-craft
# After a release: set version and the sha256 of the .dmg from the release page.
cask "glitch-craft" do
  version "1.3.0"
  sha256 :no_check

  url "https://github.com/w133y/glitch-craft/releases/download/v#{version}/glitch-craft-#{version}-macos-universal.dmg"
  name "Glitch Craft"
  desc "Layer editor for dithering, glitch and generative effects"
  homepage "https://github.com/w133y/glitch-craft"

  depends_on macos: ">= :big_sur"

  app "Glitch Craft.app"
  binary "#{appdir}/Glitch Craft.app/Contents/MacOS/glitch-craft-mcp"

  zap trash: [
    "~/Library/Application Support/GlitchCraft",
    "~/Library/Caches/GlitchCraft",
  ]

  caveats <<~EOS
    Video needs FFmpeg:  brew install ffmpeg
  EOS
end
