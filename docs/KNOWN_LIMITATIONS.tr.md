# 0.3.0-beta.1 sürümünün bilinen sınırlamaları

[English](KNOWN_LIMITATIONS.md) · Her sistemin neler yapabildiği [platform matrisinde](PLATFORM_MATRIX.md) yazıyor.

## Bütün sistemler

- Paketlerde Microsoft veya Apple imzası yok. Windows ve macOS ilk açılıştan önce uyarır. Ne yapacağınız
  [Kurulum](INSTALLATION.tr.md) sayfasında yazıyor.
- Perdeon kendini güncellemez.
- Ekran okuyucular pencereyi henüz görmüyor. Klavye her yerde çalışır.
- Ekran paylaşılırken Perdeon çökerse ekranlar, Perdeon yeniden başlayana kadar aynı görüntüde kalabilir.

## Linux Wayland

- İmleç poster ekranından uzak tutulamaz. Wayland buna izin vermez.
- GNOME posteri yalnızca birlikte gelen eklentiyle gösterir.
- KDE Plasma ekranı yalnızca `kscreen-doctor` aynalama yapabiliyorsa paylaşır (6.8.4 yapabilir, 6.3.6 yapamaz).
- Sway ve benzeri masaüstleri posteri gösterir ama ekranı paylaşamaz. Hyprland ikisini de yapar.
- Wayland üzerindeki Cinnamon ikisini de yapamaz. X11 oturumunu kullanın.

## Windows

- Paylaşım yalnızca bağlı bütün ekranlarla birlikte çalışır. Biri kapalıysa veya poster ekranı değilse reddedilir.
- Windows, çöken Perdeon'u yeniden başlatmaz. `Windows + P`, ardından *Genişlet* aynalamayı elle bitirir.
- Paylaşım bitmeden kapatılan bir TV yeniden açılınca Windows aynalamayı geri getirebilir.

## macOS

- İmleç geri alınmadan önce posterin üzerinde bir an görünebilir. Gelişmiş ayarlardaki daha sıkı koruma bir izin
  ister ve macOS bu izni her Perdeon güncellemesinde unutur.
- Poster ekranı sizinkinin altında dizilmişse macOS Dock'u oraya, posterin arkasına taşır. Ekranı yana veya üste dizin.
- Servis sürekli olarak bir işlemci çekirdeğinin yaklaşık %2-3'ünü kullanır.
- Ekran paylaşımı iki gerçek ekranlı bir Mac'te denenmedi.

Daha seyrek durumlar [değişiklik günlüğünde](../CHANGELOG.md#known-limits) ve [bekleyen işlerde](BACKLOG.md) yazıyor.
