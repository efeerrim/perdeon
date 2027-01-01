# Perdeon 0.4.0-beta.1

*[Türkçe aşağıda](#türkçe)*

## What changed

Choose one of five still posters or two silent moving scenes. You can also use a local video. Adjust the speed, loop, pause or turn on sound. A warning tells you when a video has fewer pixels than the display.

Settings shows the current version, the last check and release notes. Choose automatic checks and automatic downloads separately. Perdeon leaves installation to you and keeps running during a presentation.

After an unexpected shutdown, Perdeon handles more changes to display connections. It asks you to check the main display when it cannot identify it reliably.

## Before presenting

- Built-in scenes run locally. Local video needs ffmpeg and ffprobe. Sound also needs ffplay. In GNOME Wayland the extension displays a still frame.
- Check both displays before sharing. Closing or killing the service removes its curtain. A mirror may survive a crash until the service restarts.
- Managed installs use their package manager. Direct downloads are checked against GitHub release metadata and the checksum list. Wait until your display can be uncovered to quit and install.
- This beta needs more testing on physical displays. See [known limitations](KNOWN_LIMITATIONS.md).

## Türkçe

### Ne değişti

Beş sabit posterden veya iki sessiz hareketli sahneden birini seçebilirsiniz. Kendi videonuzu da kullanabilir, hızını ayarlayabilir, döngüye alabilir, duraklatabilir ve sesini açabilirsiniz. Video çözünürlüğü ekranınızdan düşükse bir uyarı görürsünüz.

Ayarlar’da mevcut sürümü, son kontrol zamanını ve değişiklik notlarını görebilirsiniz. Otomatik kontrol ve otomatik indirmeyi ayrı ayrı seçebilirsiniz. Kurulum zamanına siz karar verirsiniz. Perdeon sunum sırasında çalışmaya devam eder.

Beklenmedik kapanmadan sonra Perdeon daha fazla ekran değişikliğini tanır. Ana ekranı güvenle belirleyemediğinde kontrol etmenizi ister.

### Paylaşımdan önce

- Hazır sahneler bilgisayarınızda çalışır. Kendi videonuz için ffmpeg ve ffprobe, ses için ayrıca ffplay gerekir. GNOME Wayland eklentisi sabit bir kare gösterir.
- Paylaşmadan önce iki ekranı da kontrol edin. Servis kapanır veya çökerse perde kalkar. Yansıtma, servis yeniden başlayana kadar sürebilir.
- Paket yöneticisiyle kurduysanız güncellemeyi o yönetir. Doğrudan indirmelerde Perdeon, GitHub sürüm bilgilerini ve sağlama toplamlarını kontrol eder. Ekranın açılması güvenli olduğunda Perdeon’u kapatıp güncellemeyi kurun.
- Bu beta fiziksel ekranlarda ek test gerektiriyor. [Bilinen sınırlamaları](KNOWN_LIMITATIONS.tr.md) inceleyin.
