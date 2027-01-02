# 0.4.0-beta.1 sürümünün bilinen sınırlamaları

[English](KNOWN_LIMITATIONS.md) · Her sistemin neler yapabildiği [platform matrisinde](PLATFORM_MATRIX.md) yazıyor.

## Bütün sistemler

- Windows tanınmayan yayıncı uyarısı verebilir. İmzalı DMG ve uygulama Apple Silicon’da Gatekeeper
  denetiminden geçti. Temiz bir Mac’te tarayıcıdan indirme sonrası ilk açılış ve fiziksel Intel testi
  henüz yapılmadı. [Açmadan önce doğrulayın](INSTALLATION.tr.md#ilk-açılıştan-önce).
- Güncelleme kontrolü için sistemde curl gerekir. Doğrudan indirmelerde GitHub dosya özetleri ve geliştirici
  imzalı liste gerekir. Kurulumu siz başlatırsınız. Paket yöneticisiyle kurduysanız yine onu kullanın.
- Oynatma araçlarını paket içerir veya paket yöneticisi kurar. Kodek desteği dağıtıma göre değişir.
  Kare bütçesi 4096 × 2160 pikseldir. Donanım hızlandırması platforma ve sürücüye bağlıdır.
- Servis çökerse bağımsız gözcü manuel poster moduna dönmeyi dener. Sıkı korumada X11 posterinin
  altında ayrı bir siyah pencere durur. GNOME 1.4 köprüsü ikinci ekranı en fazla iki saniye siyah tutar.
  Diğer sistemlerde kurtarma sırasında masaüstü görünebilir. Süreç grubunun veya görüntü sunucusunun
  kapanması korumayı kaldırabilir. İçerik hassassa işletim sistemini kilitleyin veya ekranı ayırın.
- Linux, beklenmedik kapanmadan sonra konumu değişen ekranı EDID ile tanıyabilir. Seri numarası eksik,
  belirsiz veya tekrarlıysa doğru ekranı belirleyemeyebilir. Paylaşmadan önce ana ekranı doğrulayın.
- Ekran okuyucular pencereyi henüz görmüyor. Klavye her yerde çalışır.
- Çökme sonrası kurtarma sırasında bile yansıtma sürebilir. Paylaşımın bittiğini karşı ekranda doğrulayın.
  Poster ekran kaydını engellemez. Sıkı modda bile sistem uyarıları görünebilir.

## Linux Wayland

- İmleç poster ekranından uzak tutulamaz. Wayland buna izin vermez.
- GNOME’da hareketli posterler için Perdeon Curtain Bridge 1.4 gerekir. Eski sürümler ilk kareyi gösterir.
- KDE Plasma ekranı yalnızca `kscreen-doctor` aynalama yapabiliyorsa paylaşır (6.8.4 yapabilir, 6.3.6 yapamaz).
- Sway ve benzeri masaüstleri posteri gösterir ama ekranı paylaşamaz. Hyprland ikisini de yapar.
- Wayland üzerindeki Cinnamon ikisini de yapamaz. X11 oturumunu kullanın.

## Windows

- Paylaşım yalnızca bağlı bütün ekranlarla birlikte çalışır. Biri kapalıysa veya poster ekranı değilse reddedilir.
- Gözcü ekran düzenini geri getiremezse `Windows + P` tuşlarına basıp *Genişlet* seçeneğiyle aynalamayı bitirin.
- Paylaşım bitmeden kapatılan bir TV yeniden açılınca Windows aynalamayı geri getirebilir.

## macOS

- İmleç posterin üzerinde bir an görünebilir. Gelişmiş ayarlardaki sıkı koruma Erişilebilirlik izni ister.
  Geçici imzalı bir sürüm değiştirildiğinde macOS bu izni tekrar isteyebilir. Ekran denetimi CoreGraphics
  ile çalışır. Perdeon ekranınızı kaydetmez.
- Poster ekranı sizinkinin altında dizilmişse macOS Dock'u oraya, posterin arkasına taşır. Ekranı yana veya üste dizin.
- Tetikleyiciler için çalışan uygulamaları kontrol etmek ve hareketli posterler işlemci zamanı kullanır.
- Ekran paylaşımı iki gerçek ekranlı bir Mac'te denenmedi.

Daha seyrek durumlar [değişiklik günlüğünde](../CHANGELOG.md#known-limits) ve [bekleyen işlerde](BACKLOG.md) yazıyor.
