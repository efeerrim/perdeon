<p align="center"><a href="README.md">English</a> | <strong>Türkçe</strong></p>

<p align="center"><img src="packaging/macos/icon/perdeon.svg" width="128" height="128" alt="Perdeon logosu: bir ekran ve yanında perdenin arkasındaki ikinci ekran"></p>

<h1 align="center">Perdeon</h1>

<p align="center"><strong>Ekranların, senin kuralların.</strong><br><sub>Your displays, your rules.</sub></p>
<p align="center"><a href="https://perdeon.efeer.im/">perdeon.efeer.im</a></p>

<p align="center">
  <a href="https://github.com/efeerrim/perdeon/releases"><img src="https://img.shields.io/github/v/release/efeerrim/perdeon?include_prereleases&amp;label=s%C3%BCr%C3%BCm&amp;color=1D5FD6" alt="En yeni sürüm"></a>
  <a href="#katkı-ve-lisans"><img src="https://img.shields.io/badge/lisans-GPL--3.0--or--later-1D5FD6" alt="Lisans: GPL-3.0-or-later"></a>
  <a href="https://github.com/efeerrim/perdeon/actions/workflows/ci.yml"><img src="https://github.com/efeerrim/perdeon/actions/workflows/ci.yml/badge.svg?branch=main" alt="Otomatik testlerin sonucu"></a>
  <a href="#platform-desteği"><img src="https://img.shields.io/badge/platformlar-Linux%20%7C%20Windows%20%7C%20macOS-525866" alt="Platformlar: Linux, Windows, macOS"></a>
</p>

<p align="center">
Perdeon, karşınızdakilere bakan ekranda sizin seçtiğiniz posteri gösterir.<br>
Paylaşım sırasında açık bildirimler dahil tüm masaüstünüz karşı ekranda görünür.
</p>

> **Özel bilgileri açmadan önce karşı ekranı kontrol edin.** Perdeon çökerse poster kaybolabilir veya
> yansıtma sürebilir. Sıkı modda bile sistem uyarıları görünebilir. Bilgilerin görünmesi sakıncalıysa
> karşı ekranın bağlantısını kesin. [Kurtarma nasıl çalışır?](docs/PRIVACY_AND_SECURITY.md#5-video-and-failure-boundaries)

<p align="center">
  <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-macos-universal.dmg"><img src="docs/images/download-macos.tr.svg" width="256" height="64" alt="macOS için indir (DMG, Deneysel)"></a>
  <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-setup.exe"><img src="docs/images/download-windows.tr.svg" width="256" height="64" alt="Windows için indir (kurulum programı, Windows 11'de Beta)"></a>
  <a href="#linux"><img src="docs/images/download-linux.tr.svg" width="256" height="64" alt="Linux için indir (DEB, RPM veya TAR.GZ, Beta)"></a>
</p>

<p align="center">
  Linux: <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon_0.3.0-beta.2_amd64.deb">DEB</a> · <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-1.x86_64.rpm">RPM</a> · <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-linux-x86_64.tar.gz">TAR.GZ</a> &nbsp;|&nbsp;
  Windows: <a href="https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-portable.zip">taşınabilir ZIP</a> &nbsp;|&nbsp;
  <a href="https://github.com/efeerrim/perdeon/releases/tag/v0.3.0-beta.2">Bütün dosyalar ve sağlama toplamları</a>
</p>

<p align="center">Terminali mi seviyorsunuz? <a href="#paket-yöneticisiyle-kurulum">Homebrew, APT, DNF, AUR ve WinGet</a></p>

<p align="center"><sub><strong>Beta:</strong> temel işlevler testlerimizde çalıştı. <strong>Deneysel:</strong> az denendi, bazı şeyler çalışmayabilir. Windows 10 da Deneysel.</sub></p>

<p align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/images/home.tr.dark.png">
  <img src="docs/images/home.tr.light.png" width="780" alt="Perdeon'un ana ekranı. İki ekran çizili, ikincisinde bir karşılama posteri var. Altında üç seçenek: Poster göster, Ekranımı paylaş, Otomatik geçiş.">
</picture>
</p>

## Özellikler

**[0.4.0-beta.1](docs/RELEASE_NOTES_0.4.0-beta.1.md#türkçe) için geliştirmede**
Poster sayfasında tam siyah dahil beş sabit ve iki hareketli seçenek var. Kendi MP4, MOV, M4V, WebM veya MKV dosyanızı
döngüye alabilir, duraklatabilir ve hızını %25–200 arasında ayarlayabilirsiniz. Ses başlangıçta kapalıdır.
Hazır posterler ek araç gerektirmez. Kendi dosyalarınız için [oynatma gereksinimlerine](docs/INSTALLATION.tr.md#video-ve-güncellemeler)
bakın. Aşağıdaki bağlantılar yayımlanmış sürüme gider.

- **Karşı ekranda sizin posteriniz.** Bir resim veya düz renk, istediğiniz yerde logonuzla.
- **Tek tıkla paylaşım.** Siz posteri geri getirene kadar karşı ekran sizinkinin aynısını gösterir.
- **Otomatik geçiş.** Seçtiğiniz bir program açılınca paylaşım başlar, kapatınca poster geri gelir.
- **İmleç sizde kalır.** Posterin üzerine kaçmaz ([Wayland dışında](docs/KNOWN_LIMITATIONS.tr.md#linux-wayland)).
- **Ekranlarınız eski hâline döner.** Perdeon bir şeyi değiştirmeden önce ekran düzeninizi kaydeder.
- **Türkçe ve İngilizce, açık ve koyu.** Pencere sisteminize veya seçiminize uyar.

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/setup.tr.dark.png">
        <img src="docs/images/setup.tr.light.png" width="100%" alt="Kurulumun ilk sayfası: Perdeon'a hoş geldiniz, 5 adımın birincisi, dil seçimiyle.">
      </picture>
      <br><strong>İlk kurulum.</strong> Beş kısa adımda ekranlarınız bulunur ve poster ayarlanır.
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/automatic.tr.dark.png">
        <img src="docs/images/automatic.tr.light.png" width="100%" alt="Otomatik geçiş sayfası. Uygulama listesinde LibreOffice ve posterin dönmesinden önceki bekleme süresi var.">
      </picture>
      <br><strong>Otomatik geçiş.</strong> Uygulamaları ve Perdeon'un önce sorup sormayacağını seçin.
    </td>
  </tr>
  <tr>
    <td valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/poster.tr.dark.png">
        <img src="docs/images/poster.tr.light.png" width="100%" alt="Poster sayfası. Önizleme, arka plan resmi, logonun yeri ve boyutu.">
      </picture>
      <br><strong>Poster ve logo.</strong> Önizleme, karşı ekranda ne görüneceğini gösterir.
    </td>
    <td valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/advanced.tr.dark.png">
        <img src="docs/images/advanced.tr.light.png" width="100%" alt="Gelişmiş ayarlarda otomasyon kuralları sayfası. İzlenen programlar ve hazır seçenekler.">
      </picture>
      <br><strong>Gelişmiş ayarlar.</strong> Kurallar, profiller ve tanılama. Gerekene kadar yolunuza çıkmaz.
    </td>
  </tr>
</table>

## Nerede işe yarar?

<table>
  <tr>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens-poster.tr.dark.png">
        <img src="docs/images/screens-poster.tr.light.png" width="100%" alt="İki ekran. Soldakinde kişisel notlar açık, sağdakinde karşılama posteri var.">
      </picture>
      <br>Siz notlarınızı okursunuz. Karşınızdaki posteri görür.
    </td>
    <td width="50%" valign="top">
      <picture>
        <source media="(prefers-color-scheme: dark)" srcset="docs/images/screens-shared.tr.dark.png">
        <img src="docs/images/screens-shared.tr.light.png" width="100%" alt="İki ekran. İkisinde de aynı kat planı var.">
      </picture>
      <br>Kat planını açarsınız. İkiniz de görürsünüz.
    </td>
  </tr>
</table>

- **Toplantı odaları ve ofisler:** karşılama posterinden plana veya teklife geçin.
- **Danışmalar ve bekleme salonları:** aynı bilgisayar iş görürken karşıda bir karşılama ekranı dursun.
- **Sınıflar ve toplantı odaları:** sunum açılana kadar projeksiyonda kapak sayfası kalsın.
- **Mağazalar ve tezgâhlar:** müşteri ekranında kampanyanız, sizin ekranınızda kasanız olsun.

## Kurulum

İki ekran bağlayın. [İndirdiğiniz dosyayı doğruladıktan](docs/INSTALLATION.tr.md#indirilen-dosyayı-doğrulamak)
sonra açın. Perdeon, posteri hangi ekranda göstermek istediğinizi sorar.

0.3.0-beta.2 sürümünde uygulama içi güncelleyici ve bağımsız paket imzası yok.
İlk geçişte [0.4 betasını ayrıca doğrulayın](docs/INSTALLATION.tr.md#ilk-açılıştan-önce).
Paket yöneticisiyle kurduysanız yine onu kullanın.

### macOS

[DMG dosyasını indirin](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-macos-universal.dmg)
ve açmadan önce kaynağını doğrulayın. Bu sürüm Apple’ın noter onayından geçmedi. Gatekeeper’ı açık tutun.
macOS 12 ve sonrası, Apple Silicon ve Intel. **Deneysel.** [Adımlar](docs/INSTALLATION.tr.md#macos)

### Windows

[Kurulum programını indirin](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-setup.exe)
ve kaynağını kontrol edin. Windows zararlı yazılım bildirirse veya doğrulama başarısız olursa durun. Windows 11'de
**Beta**, Windows 10'da **Deneysel**. [Adımlar](docs/INSTALLATION.tr.md#windows)

Kurmadan kullanmak için
[taşınabilir ZIP dosyasını](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-portable.zip)
bir klasöre çıkarıp `perdeonw.exe` dosyasını açın.

### Linux

| Sisteminiz | Dosya |
|---|---|
| Debian, Ubuntu, Linux Mint | [DEB dosyasını indirin](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon_0.3.0-beta.2_amd64.deb) |
| Fedora | [RPM dosyasını indirin](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-1.x86_64.rpm) |
| Diğerleri | [TAR.GZ dosyasını indirin](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-linux-x86_64.tar.gz), klasöre çıkarıp `perdeon`'u açın |

DEB veya RPM dosyasını açtığınızda sisteminizin yazılım merkezi kurar. Hepsi 64 bit Intel ve AMD bilgisayarlar içindir.
**Beta.** [Adımlar](docs/INSTALLATION.tr.md#linux)

## Paket yöneticisiyle kurulum

Terminalden kurmayı sevenler için. Homebrew, APT ve DNF yukarıdaki dosyaların aynısını kurar, yeni sürümleri de olağan
güncellemeleriyle getirir.

| Sistem | Paket yöneticisi | Durum |
|---|---|---|
| macOS | [Homebrew Cask](#macos-homebrew) | **Kullanılabilir** |
| Debian, Ubuntu, Linux Mint | [APT](#debian-ubuntu-linux-mint-apt) | **Kullanılabilir** |
| Fedora | [DNF](#fedora-dnf) | **Kullanılabilir** |
| Arch, CachyOS, EndeavourOS | [Pacman ve AUR](#arch-cachyos-endeavouros-pacman-ve-aur) | Bu depodaki tarif: **kullanılabilir**. `yay` ve `paru`: **henüz değil** |
| Windows | [WinGet](#windows-winget) | **Henüz değil**, [kurulum programını](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-setup.exe) kullanın |

26 Aralık 2026'da herkese açık adreslerinden kuruldu: macOS 27.3'te Homebrew, Debian 13 ve Ubuntu 22.04'te APT, Fedora 44'te DNF.

### macOS: Homebrew

```bash
brew tap efeerrim/perdeon https://github.com/efeerrim/perdeon
brew install --cask efeerrim/perdeon/perdeon
```

Homebrew aynı DMG’yi dağıtır. Önce [kaynağını doğrulayın](docs/INSTALLATION.tr.md#macos). Perdeon zaten
*Uygulamalar* klasöründeyse önce onu Çöp Sepeti'ne taşıyın. Ayarlarınız kalır.

### Debian, Ubuntu, Linux Mint: APT

Debian 12, Ubuntu 22.04, Linux Mint 21 veya sonrası. İlk satır paket deposunu imza anahtarıyla birlikte ekler:

```bash
sudo wget -O /etc/apt/sources.list.d/perdeon.sources https://efeerrim.github.io/perdeon/perdeon.sources
sudo apt update
sudo apt install perdeon
```

### Fedora: DNF

İlk satır paket deposunu ekler. DNF ardından `3941 0754 F639 D947 B735  D47B 702A 9914 1CFB 4A2C` anahtarına güvenip
güvenmeyeceğinizi sorar:

```bash
sudo wget -O /etc/yum.repos.d/perdeon.repo https://efeerrim.github.io/perdeon/perdeon.repo
sudo dnf install perdeon
```

### Arch, CachyOS, EndeavourOS: Pacman ve AUR

Perdeon Arch depolarında yok, bu yüzden `pacman -S perdeon` onu bulamaz. AUR tarifi bu depoda duruyor. Perdeon'u bilgisayarınızda
derler, bu birkaç dakika sürer, ardından Pacman ile kurar:

```bash
sudo pacman -S --needed base-devel git
git clone --depth 1 https://github.com/efeerrim/perdeon.git
cd perdeon/packaging/aur
makepkg -si
```

Yayımdan önce Arch Linux'ta derlenip kuruldu, CachyOS ve EndeavourOS'ta denenmedi. Derlemek istemezseniz
[TAR.GZ dosyasını](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/perdeon-0.3.0-beta.2-linux-x86_64.tar.gz) indirin.

**Henüz kullanılamıyor:** AUR şu anda yeni hesap kabul etmediği için Perdeon orada değil. Eklendiğinde şu komutlardan biri yetecek:

```bash
yay -S perdeon
paru -S perdeon
```

### Windows: WinGet

**Henüz kullanılamıyor:** Perdeon [Microsoft'un koleksiyonuna gönderildi](https://github.com/microsoft/winget-pkgs/pull/517962) ve
inceleme bekliyor. O zamana kadar [kurulum programını](https://github.com/efeerrim/perdeon/releases/download/v0.3.0-beta.2/Perdeon-0.3.0-beta.2-windows-x64-setup.exe) kullanın. Kabul edildiğinde şu komut yetecek:

```powershell
winget install --id Perdeon.Perdeon --exact
```

## Platform desteği

| Sistem | Durum | Poster | Paylaşım | İmleci posterden uzak tutma | Ne ile denendi |
|---|---|---|---|---|---|
| Linux, X11 | **Beta** | Var | Var | Var | Debian, Ubuntu, Fedora ve Arch üzerinde sanal ekranlar |
| Linux, Wayland | **Beta** | KDE, GNOME¹, Sway, Hyprland | KDE², GNOME, Hyprland | Yok | Sanal makinede KDE Plasma 6 ve GNOME, diğerleri konteynerde |
| Windows 11 | **Beta** | Var | Var | Var | İki sanal ekranlı sanal makinede Windows 11 24H2 |
| Windows 10 | **Deneysel** | Var | Var | Var | Hiç çalıştırılmadı |
| macOS, Apple Silicon | **Deneysel** | Var | Var³ | Var, geri alınır | macOS 27.3 yüklü bir Mac, ikinci ekran benzetimle |
| macOS, Intel | **Deneysel** | Var | Var³ | Var, geri alınır | Tek ekranlı bir derleme sunucusu, kimse kullanmadı |

¹ Birlikte gelen eklentiyle. ² Yalnızca `kscreen-doctor` aynalama yapabiliyorsa: 6.8.4 yapabilir, 6.3.6 yapamaz. ³ İki gerçek ekranlı bir Mac'te denenmedi.

Sanal ekran gerçek monitörün yerini tutmaz. Tam test henüz hiçbir sistemde iki fiziksel monitörle yapılmadı.

### Bilinen sınırlamalar

- 0.4’te Ayarlar’dan otomatik kontrol ve indirmeyi ayrı ayrı seçebilirsiniz. Uygulamayı ne zaman kapatıp
  güncellemeyi kuracağınıza siz karar verirsiniz. Paket yöneticisiyle kurduysanız yine onu kullanın.
- Ekran okuyucular pencereyi henüz görmüyor. Klavye her yerde çalışır.
- Çökme sonrası kurtarma başarısız olabilir. Ekranı yeniden bağladığınızda, uyandırdığınızda veya sistemi yeniden başlattığınızda iki ekranı da kontrol edin.
- Windows'ta paylaşım, bağlı bütün ekranların katılmasını ister.
- macOS'ta servis sürekli olarak bir işlemci çekirdeğinin yaklaşık %2-3'ünü kullanır.

[Sisteme göre bütün sınırlamalar](docs/KNOWN_LIMITATIONS.tr.md) · [Ayrıntılı platform matrisi](docs/PLATFORM_MATRIX.md)

## Komut satırı, MCP ve Agent Skill

Yukarıdakilerin hiçbiri terminal gerektirmez. Perdeon'u betikle yönetmek veya bir AI ajanına kullandırmak isterseniz aynı
işlevler orada da var:

```bash
# Hangi ekranlar bağlı?
perdeon displays
# Neyin değişeceğini göster, değiştirme
perdeon poster set --outputs HDMI-1 --background poster.png --dry-run
# Şimdi veya Remmina her açıldığında paylaş
perdeon mode mirror
perdeon trigger add remmina
# Betikler için şu anki durum
perdeon status --json
```

Birlikte gelen MCP sunucusu bilgisayarınızda, standart girdi ve çıktı üzerinden çalışır. Ağ portu açmaz:

```json
{ "mcpServers": { "perdeon": { "command": "perdeon", "args": ["mcp"] } } }
```

- [Komut satırı başvurusu](docs/CLI_REFERENCE.md): bütün komutlar, JSON biçimi ve çıkış kodları (İngilizce)
- [MCP rehberi](docs/MCP_GUIDE.md): Claude, Codex ve Hermes Agent kurulumu, bütün araçlar, güvenlik kuralları (İngilizce)
- [Agent Skill](skills/perdeon/SKILL.md): ajana önce bakmayı, değişikliği önceden göstermeyi ve yalnızca isteneni değiştirmeyi öğretir (İngilizce)

## Gizlilik

Ekran denetimi çevrimdışı çalışır. Hesap, telemetri ve reklam yoktur. 0.4’ten itibaren elle kontrol ettiğinizde veya
otomatik kontrolü açtığınızda Perdeon GitHub Releases’a bağlanır. Perdeon posterlerinizi ve ayarlarınızı yüklemez.
Poster ekran kaydını engellemez. Standart modda pencereler posterin üstünde açılabilir. Perdeon’dan çıktığınızda
poster kapanır. [Gizlilik ve güvenlik](docs/PRIVACY_AND_SECURITY.md) (İngilizce)

## Katkı ve lisans

Şu anda en çok işe yarayan, iki gerçek monitörle yapılan denemelerin sonucudur. Sisteminizi ve ne olduğunu yazarak
[kayıt açın](https://github.com/efeerrim/perdeon/issues) veya [nasıl katkı verileceğini](CONTRIBUTING.md) okuyun. Güvenlik
sorunlarını [SECURITY.md](SECURITY.md) dosyasında yazdığı gibi bildirin.

[Mimari](docs/ARCHITECTURE.md) · [Ayar dosyası ve taşıma](docs/CONFIG_MIGRATION.md) · [Paketler ve sürümler](docs/PACKAGING.md) · [Değişiklik günlüğü](CHANGELOG.md)

Copyright (C) 2026 Efe Erim. Perdeon, [GNU Genel Kamu Lisansı](LICENSE) (GPL) sürüm 3 veya sonrası ile sunulan özgür bir
yazılımdır ve hiçbir garanti vermez. 0.3.0-beta.1 sürümü MIT veya Apache-2.0 ile yayımlandı ve o lisanslarla kalır.
[Kullanılan parçaların lisansları](THIRD_PARTY_LICENSES.md)
