# Perdeon v0.4.0-beta.1

[Türkçe](#türkçe) · [English](#what-changed)

## What changed

- **We did not test this beta with two physical monitors on any platform.** Try a sample document first. A crash can expose your desktop or leave mirroring active. The watchdog may fail to restore the poster.
- Choose from five still posters, two silent moving posters or a local video. Adjust the speed, loop or pause playback. Sound starts muted. Scaling a low-resolution video cannot restore missing detail.
- Settings shows the version, last check and release notes. Automatic checks and downloads are separate choices, both off on first launch. Perdeon never runs a downloaded package or restarts itself to update.
- If the service exits unexpectedly, an independent watchdog tries to restore the poster. Perdeon asks you to check the displays if it cannot identify the primary one.

## Upgrading safely

Version 0.3.0-beta.2 has no updater or independent signature check. For direct installs, [verify the Minisign signature and file checksum](https://github.com/efeerrim/perdeon/blob/v0.4.0-beta.1/docs/INSTALLATION.md#checking-a-download). Confirm the [public key](https://perdeon.efeer.im/perdeon.pub) through a separate trusted channel. If you installed through a package manager, wait for the update there.

Back up your settings and posters. End sharing, quit Perdeon when safe, then replace the app or the entire portable folder. A manual selection may return to automatic control after a restart. Check both displays.

**A poster cannot lock the screen or block recording.** Sharing shows the entire desktop. Notifications and system windows can appear over a poster. Crashes, sleep or cable changes can expose the desktop or leave mirroring active. Lock the screen or disconnect it before handling sensitive content.

- The Universal DMG and Mac app are signed with Developer ID. Both include Apple notarization tickets. Keep Gatekeeper enabled. [Mac installation steps](https://github.com/efeerrim/perdeon/blob/v0.4.0-beta.1/docs/INSTALLATION.md#macos)
- The Windows installer has no Authenticode signature. Minisign authenticates the checksum list. Windows may show a publisher warning.
- Moving posters on GNOME Wayland require Curtain Bridge 1.4. [Known limitations](https://github.com/efeerrim/perdeon/blob/v0.4.0-beta.1/docs/KNOWN_LIMITATIONS.md)

## Türkçe

### Ne değişti

- **Bu betayı hiçbir platformda iki fiziksel monitörle denemedik.** Önce örnek bir belgeyle kontrol edin. Perdeon çökerse masaüstünüz görünebilir veya yansıtma sürebilir. Gözcü posteri geri getiremeyebilir.
- Beş sabit poster, iki sessiz hareketli poster veya kendi videonuzu seçebilirsiniz. Hızı ve döngüyü ayarlayabilir, oynatmayı duraklatabilirsiniz. Ses başlangıçta kapalıdır. Düşük çözünürlüklü videoyu büyütmek görüntüye ayrıntı eklemez.
- Ayarlar, sürümü, son kontrol zamanını ve değişiklik notlarını gösterir. Otomatik kontrol ve indirme ayrı seçeneklerdir. İlk açılışta ikisi de kapalıdır. Perdeon indirilen paketi kendiliğinden çalıştırmaz veya uygulamayı yeniden başlatmaz.
- Servis beklenmedik biçimde kapanırsa bağımsız gözcü posteri geri getirmeyi dener. Ana ekran belirlenemediğinde ekranları kontrol etmeniz istenir.

### Güvenli geçiş

0.3.0-beta.2’de güncelleyici ve bağımsız imza kontrolü yok. Doğrudan kurulumda [Minisign imzasını ve dosya özetini doğrulayın](https://github.com/efeerrim/perdeon/blob/v0.4.0-beta.1/docs/INSTALLATION.tr.md#indirilen-dosyayı-doğrulamak). [Açık anahtarı](https://perdeon.efeer.im/perdeon.pub) ayrı, güvenilir bir kanaldan doğrulayın. Paket yöneticisi kullandıysanız aynı kanalı bekleyin.

Ayarlarınızı ve posterlerinizi yedekleyin. Paylaşımı bitirin, güvenli olduğunda Perdeon’dan çıkın ve uygulamayı veya taşınabilir klasörün tamamını değiştirin. Yeniden açılışta elle yaptığınız seçim otomatiğe dönebilir. İki ekranı da kontrol edin.

**Poster ekranı kilitlemez ve kaydı engellemez.** Paylaşım tüm masaüstünü gösterir. Bildirimler ve sistem pencereleri posterin önüne geçebilir. Çökme, uyku veya kablo değişiminde masaüstü görünebilir ya da yansıtma sürebilir. Hassas içerikte ekranı kilitleyin veya ayırın.

- Universal DMG ve Mac uygulaması Developer ID ile imzalandı. Apple’ın noter onayı her iki dosyaya da eklendi. Gatekeeper’ı açık tutun. [Mac kurulum adımları](https://github.com/efeerrim/perdeon/blob/v0.4.0-beta.1/docs/INSTALLATION.tr.md#macos)
- Windows kurulum dosyasının Authenticode imzası yoktur. Minisign, imzalanan dosya listesini doğrular. Windows yayıncı uyarısı gösterebilir.
- GNOME Wayland’da hareketli poster için Curtain Bridge 1.4 gerekir. [Bilinen sınırlamalar](https://github.com/efeerrim/perdeon/blob/v0.4.0-beta.1/docs/KNOWN_LIMITATIONS.tr.md)

### Kaynaklar / Sources

- Perdeon · GPL-3.0-or-later · `perdeon-0.4.0-beta.1-source.tar.gz`
- FFmpeg 9.1 · LGPL-2.1-or-later · SDL 2.32.10 · zlib · `media-source.tar.gz`
- AppImage · `perdeon-0.4.0-beta.1-appimage-runtime-source.tar.gz`
