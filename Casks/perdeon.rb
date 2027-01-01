cask "perdeon" do
  version "0.3.0-beta.2"
  sha256 "2a06b9d31e5c2d6d6d559a4f4c04ca51985fa9fd9a3f11acda5bc3ff5e536a7b"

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
    This build lacks Apple notarization. Keep Gatekeeper enabled and verify the source
    before opening Perdeon. See https://github.com/efeerrim/perdeon/blob/main/docs/INSTALLATION.md#macos

    Finish sharing and quit Perdeon before updating. Open it again afterwards.
  EOS
end
