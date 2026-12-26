# Perdeon 0.3.0-beta.2

*[Türkçe aşağıda](#türkçe)*

Perdeon shows a poster of your choice on the screen that faces other people and shares your own screen only when you want
it to. It works offline and without an account. This is a test version.

**Try it on a computer you do not depend on.** It has not been through the complete test with two real monitors on any
system.

## What changed

Perdeon is now under the GNU General Public License, version 3 or later (`GPL-3.0-or-later`), instead of MIT or Apache-2.0.
What the program does is the same as in 0.3.0-beta.1, so there is no need to update for a function. The libraries inside keep
their own licenses, and their notices and license texts are now complete in `THIRD_PARTY_LICENSES.md`. Version 0.3.0-beta.1
stays online under the licenses it was published with.

## Which download

| System | Status | File |
|---|---|---|
| Debian, Ubuntu, Linux Mint | Beta (X11 and Wayland) | `perdeon_0.3.0-beta.2_amd64.deb` |
| Fedora | Beta (X11 and Wayland) | `perdeon-0.3.0-beta.2-1.x86_64.rpm` |
| Other Linux systems | Beta (X11 and Wayland) | `perdeon-0.3.0-beta.2-linux-x86_64.tar.gz` |
| Linux without a window | Beta | `perdeon-0.3.0-beta.2-linux-x86_64-headless.tar.gz` |
| Windows 11 | Beta | `Perdeon-0.3.0-beta.2-windows-x64-setup.exe` |
| Windows 10 (1607 or later) | Experimental | the same |
| Windows without installation | as above | `Perdeon-0.3.0-beta.2-windows-x64-portable.zip` |
| macOS 12 or later, Apple Silicon | Experimental | `Perdeon-0.3.0-beta.2-macos-universal.dmg` |
| macOS 12 or later, Intel | Experimental | the same |

*Beta:* the main functions worked in virtual machines and on virtual screens. *Experimental:* little was tested, and things
may not work. Windows 10 was never run. On macOS one Apple Silicon Mac was used, with a simulated second screen; on Intel
the program was only built and started.

## Before you install

The files are not signed by Microsoft or Apple, so the system warns before the first start. Compare the checksum with
`SHA256SUMS.txt` first.

- **Windows:** at *Windows protected your PC* choose *More info*, then *Run anyway*.
- **macOS:** open Perdeon once, then choose *Open Anyway* in *System Settings*, *Privacy & Security*.

The [installation guide](https://github.com/efeerrim/perdeon/blob/main/docs/INSTALLATION.md) goes through every step without a
terminal. Homebrew, APT and DNF work too; the
[README](https://github.com/efeerrim/perdeon#install-with-a-package-manager) has the commands. WinGet and the AUR do not have
Perdeon yet.

## Known limitations

**All systems**
- Perdeon does not update itself.
- Screen readers do not see the window yet. The keyboard works everywhere.
- After a crash while the screen is shared, the screens can stay mirrored until Perdeon starts again.

**Linux Wayland**
- The pointer cannot be kept off the poster screen.
- GNOME shows the poster only with the included extension.
- KDE Plasma shares the screen only if its `kscreen-doctor` can mirror (6.8.4 can, 6.3.6 cannot).
- Sway and similar desktops show the poster but cannot share the screen.
- Cinnamon on Wayland can do neither. Use its X11 session.

**Windows**
- Sharing works only with all connected screens at once, and not while one of them is switched off.
- Windows does not start Perdeon again after a crash. `Windows + P`, then *Extend*, ends a mirror by hand.
- If a TV is switched off before sharing ends, Windows can mirror again when the TV is back on.

**macOS**
- The pointer can show up on the poster for a moment before it is put back. The stricter guard in the advanced settings
  needs a permission, which macOS forgets with every update.
- Arrange the poster screen beside or above yours. If it is below, macOS moves the Dock there, behind the poster.
- The service uses about 2 to 3% of one processor core all the time.
- Sharing the screen has not been tried on a Mac with two real screens.

Rarer cases: [changelog](https://github.com/efeerrim/perdeon/blob/v0.3.0-beta.2/CHANGELOG.md#known-limits).

## Reporting a problem

Open an [issue](https://github.com/efeerrim/perdeon/issues) and say which system you use, how the screens are arranged and
what you expected. `perdeon diagnose` prints a report. Read it before you post it. Security problems:
[SECURITY.md](https://github.com/efeerrim/perdeon/blob/v0.3.0-beta.2/SECURITY.md).

---

## Türkçe

Perdeon, karşınızdakilere bakan ekranda seçtiğiniz posteri gösterir ve kendi ekranınızı yalnızca siz isteyince paylaşır.
İnternet ve hesap gerektirmez. Bu bir deneme sürümü.

**İşinizin bağlı olmadığı bir bilgisayarda deneyin.** Tam test henüz hiçbir sistemde iki gerçek monitörle yapılmadı.

### Ne değişti

Perdeon artık MIT veya Apache-2.0 yerine GNU Genel Kamu Lisansı sürüm 3 veya sonrası (`GPL-3.0-or-later`) ile sunuluyor.
Programın yaptıkları 0.3.0-beta.1 ile aynı, yani bir işlev için güncellemeniz gerekmez. İçindeki kütüphaneler kendi
lisanslarıyla kalıyor. Bunların bildirimleri ve lisans metinleri artık `THIRD_PARTY_LICENSES.md` dosyasında eksiksiz.
0.3.0-beta.1 sürümü, yayımlandığı lisanslarla erişilebilir kalıyor.

### Hangi dosya

| Sistem | Durum | Dosya |
|---|---|---|
| Debian, Ubuntu, Linux Mint | Beta (X11 ve Wayland) | `perdeon_0.3.0-beta.2_amd64.deb` |
| Fedora | Beta (X11 ve Wayland) | `perdeon-0.3.0-beta.2-1.x86_64.rpm` |
| Diğer Linux sistemleri | Beta (X11 ve Wayland) | `perdeon-0.3.0-beta.2-linux-x86_64.tar.gz` |
| Penceresiz Linux | Beta | `perdeon-0.3.0-beta.2-linux-x86_64-headless.tar.gz` |
| Windows 11 | Beta | `Perdeon-0.3.0-beta.2-windows-x64-setup.exe` |
| Windows 10 (1607 ve sonrası) | Deneysel | aynı dosya |
| Kurulumsuz Windows | yukarıdaki gibi | `Perdeon-0.3.0-beta.2-windows-x64-portable.zip` |
| macOS 12 ve sonrası, Apple Silicon | Deneysel | `Perdeon-0.3.0-beta.2-macos-universal.dmg` |
| macOS 12 ve sonrası, Intel | Deneysel | aynı dosya |

*Beta:* temel işlevler sanal makinelerde ve sanal ekranlarda çalıştı. *Deneysel:* az denendi, bazı şeyler çalışmayabilir.
Windows 10'da hiç çalıştırılmadı. macOS'ta tek bir Apple Silicon Mac, benzetilmiş ikinci ekranla kullanıldı. Intel'de
program yalnızca derlendi ve başlatıldı.

### Kurmadan önce

Dosyalarda Microsoft veya Apple imzası yok, bu yüzden sistem ilk açılıştan önce uyarır. Önce sağlama toplamını
`SHA256SUMS.txt` ile karşılaştırın.

- **Windows:** *Windows kişisel bilgisayarınızı korudu* uyarısında *Ek bilgi*, ardından *Yine de çalıştır* seçin.
- **macOS:** Perdeon'u bir kez açın, sonra *Sistem Ayarları*, *Gizlilik ve Güvenlik* bölümünde *Yine de Aç* seçin.

[Kurulum rehberi](https://github.com/efeerrim/perdeon/blob/main/docs/INSTALLATION.tr.md) her adımı terminal olmadan anlatıyor.
Homebrew, APT ve DNF de çalışıyor, komutları
[README](https://github.com/efeerrim/perdeon/blob/main/README.tr.md#paket-yöneticisiyle-kurulum) sayfasında. Perdeon WinGet'te ve AUR'da
henüz yok.

### Bilinen sınırlamalar

**Bütün sistemler**
- Perdeon kendini güncellemez.
- Ekran okuyucular pencereyi henüz görmüyor. Klavye her yerde çalışır.
- Ekran paylaşılırken Perdeon çökerse ekranlar, Perdeon yeniden başlayana kadar aynı görüntüde kalabilir.

**Linux Wayland**
- İmleç poster ekranından uzak tutulamaz.
- GNOME posteri yalnızca birlikte gelen eklentiyle gösterir.
- KDE Plasma ekranı yalnızca `kscreen-doctor` aynalama yapabiliyorsa paylaşır (6.8.4 yapabilir, 6.3.6 yapamaz).
- Sway ve benzeri masaüstleri posteri gösterir ama ekranı paylaşamaz.
- Wayland üzerindeki Cinnamon ikisini de yapamaz. X11 oturumunu kullanın.

**Windows**
- Paylaşım yalnızca bağlı bütün ekranlarla birlikte çalışır, biri kapalıysa çalışmaz.
- Windows, çöken Perdeon'u yeniden başlatmaz. `Windows + P`, ardından *Genişlet* aynalamayı elle bitirir.
- Paylaşım bitmeden kapatılan bir TV yeniden açılınca Windows aynalamayı geri getirebilir.

**macOS**
- İmleç geri alınmadan önce posterin üzerinde bir an görünebilir. Gelişmiş ayarlardaki daha sıkı koruma bir izin ister ve
  macOS bu izni her güncellemede unutur.
- Poster ekranını sizinkinin yanına veya üstüne dizin. Altta olursa macOS Dock'u oraya, posterin arkasına taşır.
- Servis sürekli olarak bir işlemci çekirdeğinin yaklaşık %2-3'ünü kullanır.
- Ekran paylaşımı iki gerçek ekranlı bir Mac'te denenmedi.

### Sorun bildirmek

Bir [issue](https://github.com/efeerrim/perdeon/issues) açın. Sisteminizi, ekranların dizilişini ve ne beklediğinizi yazın.
`perdeon diagnose` bir rapor yazdırır. Göndermeden önce okuyun.
