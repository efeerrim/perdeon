# Perdeon 0.4.0-beta.1

*[Türkçe aşağıda](#türkçe)*

## What changed

Choose one of five still posters or two silent moving scenes. You can also use a local video. Adjust the speed, loop, pause or turn on sound. A warning tells you when a video has fewer pixels than the display.

Settings shows the current version, the last check and release notes. Choose automatic checks and automatic downloads separately. Perdeon leaves installation to you and keeps running during a presentation.

After an unexpected shutdown, Perdeon handles more changes to display connections. It asks you to check the main display when it cannot identify it reliably.

## Before presenting

- Packages provide video playback automatically. GNOME Wayland needs the included Curtain Bridge 1.4 for motion.
- Check both displays before sharing. After a crash the watchdog attempts to restore the poster with automation off. Recovery can leave the desktop visible or mirroring active.
- Upgrading from 0.3.0-beta.2 requires a manual [signature and file check](https://github.com/efeerrim/perdeon/blob/v0.4.0-beta.1/docs/INSTALLATION.md#checking-a-download) for direct installs. The old app has no updater. End sharing before quitting. Use your package manager for managed copies.
- On macOS, keep Gatekeeper enabled. The ad hoc signature and the independent download signature do not provide Apple notarization.
- Bundles include FFmpeg 9.1 (LGPL 2.1+) and SDL 2.32.10 (zlib). Download the corresponding source archives and build script in `media-source.tar.gz` from this release.
- This beta needs more testing on physical displays. See [known limitations](KNOWN_LIMITATIONS.md).

## Türkçe

### Ne değişti

Beş sabit posterden veya iki sessiz hareketli sahneden birini seçebilirsiniz. Kendi videonuzu da kullanabilir, hızını ayarlayabilir, döngüye alabilir, duraklatabilir ve sesini açabilirsiniz. Video çözünürlüğü ekranınızdan düşükse bir uyarı görürsünüz.

Ayarlar’da mevcut sürümü, son kontrol zamanını ve değişiklik notlarını görebilirsiniz. Otomatik kontrol ve otomatik indirmeyi ayrı ayrı seçebilirsiniz. Kurulum zamanına siz karar verirsiniz. Perdeon sunum sırasında çalışmaya devam eder.

Beklenmedik kapanmadan sonra Perdeon daha fazla ekran değişikliğini tanır. Ana ekranı güvenle belirleyemediğinde kontrol etmenizi ister.

### Paylaşımdan önce

- Paketler video oynatma araçlarını otomatik sağlar. GNOME Wayland’da hareket için birlikte gelen Curtain Bridge 1.4 gerekir.
- Paylaşmadan önce iki ekranı da kontrol edin. Servis çökerse gözcü otomatik geçişi kapatarak posteri geri getirmeyi dener. Kurtarma sırasında masaüstü görünebilir veya yansıtma sürebilir.
- 0.3.0-beta.2’de güncelleyici yok. Doğrudan kurulumda [imzayı ve dosyayı elle doğrulayın](https://github.com/efeerrim/perdeon/blob/v0.4.0-beta.1/docs/INSTALLATION.tr.md#indirilen-dosyayı-doğrulamak). Çıkmadan önce paylaşımı bitirin. Paket yöneticisiyle kurduysanız yine onu kullanın.
- macOS’ta Gatekeeper’ı açık tutun. Yerel uygulama imzası ve bağımsız indirme imzası Apple noter onayı sağlamaz.
- FFmpeg 9.1 (LGPL 2.1+) ve SDL 2.32.10 (zlib) içeren paketlerin kaynakları ve derleme betiği bu sürümün `media-source.tar.gz` dosyasındadır.
- Bu beta fiziksel ekranlarda ek test gerektiriyor. [Bilinen sınırlamaları](KNOWN_LIMITATIONS.tr.md) inceleyin.
