# 0.4.0-beta.1 sürümünün bilinen sınırlamaları

[English](KNOWN_LIMITATIONS.md) · Her sistemin neler yapabildiği [platform matrisinde](PLATFORM_MATRIX.md) yazıyor.

## Bütün sistemler

- Paketlerde Microsoft veya Apple imzası yok. Windows ve macOS ilk açılıştan önce uyarır. Ne yapacağınız
  [Kurulum](INSTALLATION.tr.md) sayfasında yazıyor.
- Güncelleme kontrolü için sistemde curl gerekir. Doğrudan indirmelerde GitHub dosya özetleri ve SHA256SUMS.txt
  gerekir. Kurulumu siz başlatırsınız. Paket yöneticisiyle kurduysanız yine onu kullanın.
- İki hareketli hazır poster ek araç gerektirmez. Kendi videonuz için FFmpeg ve ffprobe, ses için ayrıca ffplay
  gerekir. Hızlandırma kullanılan kodeklere ve sürücüye bağlıdır. Çıkış kareleri 4K ile sınırlıdır.
- Servis zorla kapatıldığında masaüstü hemen görünebilir. Çökme sonrası aynı bağlantıya başka ekran takıldıysa
  ve sistem ana ekranı belirtmediyse Perdeon dış ekranı örtmeyi tercih eder. Paylaşmadan önce ana ekranı
  kontrol edin veya açıkça seçin.
- Ekran okuyucular pencereyi henüz görmüyor. Klavye her yerde çalışır.
- Ekran paylaşılırken Perdeon çökerse ekranlar, Perdeon yeniden başlayana kadar aynı görüntüde kalabilir.

## Linux Wayland

- İmleç poster ekranından uzak tutulamaz. Wayland buna izin vermez.
- GNOME posteri yalnızca birlikte gelen eklentiyle gösterir. Hareketli posterler sabit bir kare olarak görünür.
- KDE Plasma ekranı yalnızca `kscreen-doctor` aynalama yapabiliyorsa paylaşır (6.8.4 yapabilir, 6.3.6 yapamaz).
- Sway ve benzeri masaüstleri posteri gösterir ama ekranı paylaşamaz. Hyprland ikisini de yapar.
- Wayland üzerindeki Cinnamon ikisini de yapamaz. X11 oturumunu kullanın.

## Windows

- Paylaşım yalnızca bağlı bütün ekranlarla birlikte çalışır. Biri kapalıysa veya poster ekranı değilse reddedilir.
- Windows, çöken Perdeon'u yeniden başlatmaz. `Windows + P`, ardından *Genişlet* aynalamayı elle bitirir.
- Paylaşım bitmeden kapatılan bir TV yeniden açılınca Windows aynalamayı geri getirebilir.

## macOS

- İmleç posterin üzerinde bir an görünebilir. Gelişmiş ayarlardaki sıkı koruma Erişilebilirlik izni ister.
  Geçici imzalı bir sürüm değiştirildiğinde macOS bu izni tekrar isteyebilir. Ekran denetimi CoreGraphics
  ile çalışır. Perdeon ekranınızı kaydetmez.
- Poster ekranı sizinkinin altında dizilmişse macOS Dock'u oraya, posterin arkasına taşır. Ekranı yana veya üste dizin.
- Tetikleyiciler için çalışan uygulamaları kontrol etmek ve hareketli posterler işlemci zamanı kullanır.
- Ekran paylaşımı iki gerçek ekranlı bir Mac'te denenmedi.

Daha seyrek durumlar [değişiklik günlüğünde](../CHANGELOG.md#known-limits) ve [bekleyen işlerde](BACKLOG.md) yazıyor.
