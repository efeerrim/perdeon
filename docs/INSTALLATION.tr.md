# Perdeon Kurulumu

[English](INSTALLATION.md)

Bu sayfadaki hiçbir adım terminal gerektirmez. Perdeon'u güncellediğinizde veya kaldırdığınızda ayarlarınız ve posterleriniz yerinde kalır.

| Sistem | Durum | [İndirme sayfasındaki](https://github.com/efeerrim/perdeon/releases) dosya |
|---|---|---|
| Windows 11 | Beta | `Perdeon-0.3.0-beta.2-windows-x64-setup.exe` |
| Windows 10 (1607 veya üstü) | Deneysel | aynı dosya |
| macOS 12 veya üstü, Apple Silicon ve Intel | Deneysel | `Perdeon-0.3.0-beta.2-macos-universal.dmg` |
| Debian, Ubuntu, Linux Mint | Beta | `perdeon_0.3.0-beta.2_amd64.deb` |
| Fedora | Beta | `perdeon-0.3.0-beta.2-1.x86_64.rpm` |
| Diğer Linux sistemleri (x86-64) | Beta | `perdeon-0.3.0-beta.2-linux-x86_64.tar.gz` |

Henüz çalışmayanlar [bilinen sınırlamalarda](KNOWN_LIMITATIONS.tr.md) yazılı. Homebrew, APT, DNF ve AUR tarifinin
komutları ile WinGet'in durumu [README](../README.tr.md#paket-yöneticisiyle-kurulum) sayfasında.

## İlk Açılıştan Önce

Yayımlanmış beta paketlerinde işletim sisteminin doğruladığı bir yayıncı imzası yok. Yalnız projenin bağlantılarını
kullanın ve dosya özetini karşılaştırın. 0.4.0-beta.1 için [imzalı listeyi](PACKAGING.md#developer-signature)
ayrı bir kanaldan edindiğiniz açık anahtarla doğrulayın. Dosya özeti tek başına yayıncının kimliğini kanıtlamaz.

## Windows

1. `Perdeon-0.3.0-beta.2-windows-x64-setup.exe` dosyasını açın.
2. *Windows kişisel bilgisayarınızı korudu* uyarısında **Ek bilgi**, sonra **Yine de çalıştır** seçin.
3. Perdeon'un bilgisayarla birlikte açılıp açılmayacağını seçin, sonra **Kur** düğmesine tıklayın. Yönetici parolası gerekmez.
4. Son sayfada Perdeon'u başlatma kutusunu işaretli bırakın. Perdeon açılır ve ekranlarınızı bulur.

Perdeon bundan sonra Başlat menüsündedir.

- **Güncelleme:** Ekranın açılması güvenli olduğunda Perdeon’dan çıkıp yeni sürümün kurulum dosyasını açın. Ayarlarınız korunur.
- **Kaldırma:** *Ayarlar*, *Uygulamalar*, *Yüklü uygulamalar*, Perdeon, *Kaldır*. Ayarlar ve posterler `%APPDATA%\Perdeon` klasöründe kalır. Onları da istemiyorsanız klasörü silin.
- **Kurmadan kullanma:** `Perdeon-0.3.0-beta.2-windows-x64-portable.zip` dosyasını istediğiniz yere çıkarın ve `perdeonw.exe` dosyasını açın.

## macOS

1. `Perdeon-0.3.0-beta.2-macos-universal.dmg` dosyasını açın ve **Perdeon**'u **Applications** (Uygulamalar) klasörüne sürükleyin.
2. Kaynağı ve dosyayı doğrulayın. Yerel derlemelerde ve bağımsız imzasını kontrol ettiğiniz betalarda bile macOS
   uyarı gösterebilir. [Apple’ın açıklamasını](https://support.apple.com/tr-tr/102445) okuyun. Kaynak belirsizse
   veya macOS zararlı ya da hasarlı bir dosya bildirirse durun.
3. Yalnızca güvendiğiniz, doğrulanmış bir kopya için ilk denemeden sonra *Gizlilik ve Güvenlik* bölümünde
   **Yine de Aç** seçeneği çıkabilir. Gatekeeper’ı açık bırakın. Yönetilen Mac’ler bu istisnaya izin vermeyebilir.

Perdeon başlangıçta hiçbir izin istemez. İzin gerektiren bir işlevi açtığınızda pencere bunu söyler:

- Gelişmiş ayarlardaki **sıkı imleç koruması** *Erişilebilirlik* izni ister. macOS 27.3 bu sayfaya *System & App Protection Override* adını veriyor. Standart koruma izin istemez.
- Apple imzası olmadığı sürece izinler Perdeon'un tek bir sürümüne aittir. Güncellemeden sonra yeniden verin.

*Sistem Ayarları*, *Ekranlar* bölümünde poster ekranını kendi ekranınızın yanına veya üstüne yerleştirin. macOS Dock'u en alttaki ekranda tutar. Poster ekranı altta kalırsa Dock da posterin arkasında kalır.

- **Güncelleme:** Pencereyi kapatın, menü çubuğu simgesinden *Perdeon'dan çık*'ı seçin. Yeni sürümü *Applications* klasörüne sürükleyin ve *Değiştir*'i seçin.
- **Kaldırma:** Ayarlardan *Bilgisayar açılınca Perdeon da açılsın* seçeneğini kapatın, *Perdeon'dan çık*'ı seçin, sonra Perdeon'u *Uygulamalar* klasöründen Çöp Sepeti'ne taşıyın. Ayarlar ve posterler `~/Library/Application Support/Perdeon` klasöründe kalır.

## Linux

**Debian, Ubuntu, Linux Mint:** `.deb` dosyasını açın. Sisteminizin yazılım merkezi veya paket yükleyicisi kurar.
**Fedora:** `.rpm` dosyasını aynı şekilde açın. rpm kullanan diğer sistemler denenmedi.

Sonra Perdeon'u uygulama menüsünden açın. Ekranlarınızı bulur ve bilmesi gerekenleri sorar.

- **Wayland üzerinde GNOME**, posteri yalnızca küçük bir eklentiyle gösterir. Eklenti Perdeon'un içindedir, pencere açmayı önerir. Ardından bir kez oturumu kapatıp açın.
- **Wayland üzerinde KDE Plasma**, ekranı Plasma'nın parçası olan `kscreen-doctor` ile paylaşır.
- **Güncelleme:** Yeni sürümün paketini açın.
- **Kaldırma:** Yazılım merkezinden Perdeon'u kaldırın. Ayarlar ve posterler `~/.config/perdeon` ve `~/.local/share/perdeon` klasörlerinde kalır.

**Diğer sistemler:** `.tar.gz` dosyasını çıkarın ve `perdeon` dosyasını açın. *Bilgisayar açılınca Perdeon da açılsın* seçeneğini açtığınızda Perdeon uygulama menüsüne de eklenir. `headless` arşivinde pencere yoktur, sunucular ve betikler içindir.

## İndirilen Dosyayı Doğrulamak

İndirme sayfasındaki `SHA256SUMS.txt` her dosyanın sağlama toplamını listeler.

- Windows: `Get-FileHash .\Perdeon-0.3.0-beta.2-windows-x64-setup.exe`
- macOS: `shasum -a 256 Perdeon-0.3.0-beta.2-macos-universal.dmg`
- Linux: `sha256sum -c SHA256SUMS.txt --ignore-missing`

## Video ve güncellemeler

0.4.0-beta.1’de kendi MP4, M4V, MOV, WebM veya MKV dosyanızı seçebilirsiniz. Windows ve macOS paketleri ile
taşınabilir Linux arşivi oynatma araçlarını içerir. Taşınabilir sürümü taşırken tüm klasörü birlikte taşıyın.
Debian, Fedora ve Arch’ta paket yöneticisi bağımlılıkları kurar. Kodek desteği ve hızlandırma pakete ve sürücüye
bağlıdır. Videoyu büyütmek kaynakta eksik olan ayrıntıları geri getirmez.

GNOME Wayland’da Ayarlar’dan Perdeon Curtain Bridge 1.4’ü etkinleştirin. GNOME eski kopyayı yüklemişse
uygun olduğunda oturumu kapatıp açın. Eski eklentiler ilk kareyi gösterir.

İlk açılıştaki iki seçenek bağımsızdır ve varsayılan olarak kapalıdır. İkisini de Ayarlar’dan değiştirebilirsiniz.
Otomatik kontrol yaklaşık günde bir kez çalışır. Yalnız otomatik indirmeyi açarsanız *Güncellemeleri kontrol et*
düğmesi indirmeyi başlatabilir. Perdeon sistemdeki `curl` ile GitHub Releases’a bağlanır. Doğrudan indirmelerde
geliştirici imzasını ve dosya özetini doğrular. İndirdiği dosyayı çalıştırmaz.
Dosya hazır olduğunda Ayarlar’daki *İndirilen dosyayı göster* düğmesini kullanın. Paylaşım bittikten sonra uygun zamanda
Perdeon’dan çıkıp kurulumu başlatın. Paket yöneticisiyle kurduysanız yine onu kullanın. Bu sayfadaki yayımlanmış
indirme örnekleri önceki sürüme aittir.

Terminalden kurulum ve paketleri kendiniz derleme bölümleri [İngilizce rehberde](INSTALLATION.md#from-a-terminal).
