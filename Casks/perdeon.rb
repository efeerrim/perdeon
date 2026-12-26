cask "perdeon" do
  version "0.3.0-beta.2"
  sha256 "0000000000000000000000000000000000000000000000000000000000000000"

  url "https://github.com/efeerrim/perdeon/releases/download/v#{version}/Perdeon-#{version}-macos-universal.dmg"
  name "Perdeon"
  desc "Shows a poster on the second screen and shares the main one on request"
  homepage "https://github.com/efeerrim/perdeon"

  depends_on macos: :monterey

  app "Perdeon.app"
  binary "#{appdir}/Perdeon.app/Contents/MacOS/perdeon"

  # `perdeon quit` puts the screens back before it ends the service.
  uninstall early_script: {
              executable:   "#{appdir}/Perdeon.app/Contents/MacOS/perdeon",
              args:         ["quit"],
              must_succeed: false,
            },
            quit:         "io.perdeon.app"

  # Only `brew uninstall --zap` removes settings and posters.
  zap launchctl: "io.perdeon.agent",
      trash:     "~/Library/Application Support/Perdeon"

  caveats <<~EOS
    Perdeon is not signed by Apple, so macOS refuses the first start. Open it once, then choose
    "Open Anyway" in System Settings > Privacy & Security.

    An update ends Perdeon. Open it again afterwards.
  EOS
end
