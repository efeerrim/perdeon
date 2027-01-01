# Perdeon Kurulumu

[English](INSTALLATION.md)

Tabloda yayımlanmış dosyalar var. Aşağıdaki doğrulama adımları ilk imzalı betayı da kapsar.
Eski sürümü değiştirirken ayarlarınızı ve özgün poster dosyalarınızı saklayın.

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

**0.3.0-beta.2’den 0.4.0-beta.1’e geçiş.** Eski uygulamada güncelleyici ve geliştirici imzası denetimi yok.

1. Paket yöneticisiyle kurduysanız güncellemenin o kanala gelmesini bekleyin. Doğrudan kurulumda
   [yeni paketi kendiniz doğrulayın](#indirilen-dosyayı-doğrulamak). Eski beta bunu yapamaz.
2. Çalışmanızı kaydedin. Ayarlarınızı ve kullandığınız poster dosyalarını yedekleyin. Paylaşımı bitirin,
   gerekiyorsa karşı ekranı ayırın ve **Perdeon’dan çıkın**. Ayarlar penceresini kapatınca servis çalışmayı sürdürür.
3. Uygulamayı veya taşınabilir klasörün **tamamını** değiştirin. Eski sürümü ayrı tutun.
   Perdeon’u açınca ekran seçimini ve posteri kontrol edin. Otomatik kontrol ve indirme tercihlerini ayrı ayrı
   seçin. Özel bilgileri açmadan önce karşı ekrana bakın. Sorun çıkarsa ekranı ayırıp eski sürümü ve yedeği geri yükleyin.

## Windows

1. `Perdeon-0.3.0-beta.2-windows-x64-setup.exe` dosyasını açın.
2. Windows zararlı yazılım bildirirse veya dosyayı ve yayıncıyı doğrulayamıyorsanız durun. Kurumunuzun güvenlik kurallarına uyun.
3. Perdeon'un bilgisayarla birlikte açılıp açılmayacağını seçin, sonra **Kur** düğmesine tıklayın. Yönetici parolası gerekmez.
4. Son sayfada Perdeon'u başlatma kutusunu işaretli bırakın. Perdeon açılır ve ekranlarınızı bulur.

Perdeon bundan sonra Başlat menüsündedir.

- **Güncelleme:** Ekranın açılması güvenli olduğunda Perdeon’dan çıkıp yeni sürümün kurulum dosyasını açın. Ayarlarınız korunur.
- **Kaldırma:** *Ayarlar*, *Uygulamalar*, *Yüklü uygulamalar*, Perdeon, *Kaldır*. Ayarlar ve posterler `%APPDATA%\Perdeon` klasöründe kalır. Onları da istemiyorsanız klasörü silin.
- **Kurmadan kullanma:** `Perdeon-0.3.0-beta.2-windows-x64-portable.zip` dosyasını istediğiniz yere çıkarın ve `perdeonw.exe` dosyasını açın.

## macOS

1. [DMG dosyasını açmadan önce doğrulayın](#indirilen-dosyayı-doğrulamak). Kapalı betada Minisign yoksa
   tam olarak bu DMG’nin SHA-256 özetini geliştiriciden, kimliğini doğrulayabildiğiniz ayrı bir kanaldan alın.
   Terminal’e `shasum -a 256` yazın, bir boşluk bırakın, DMG’yi pencereye sürükleyip Return’e basın.
   64 karakterin tamamını karşılaştırın. Aynı indirme sayfasındaki özet tek başına yayıncının kimliğini kanıtlamaz.
2. Doğruladığınız DMG’yi açın. **Perdeon**’u **Uygulamalar**’a sürükleyin, disk görüntüsünü çıkarın ve
   uygulamayı bu klasörden açın. Güncellemede önce menü çubuğundan *Perdeon’dan Çık*’ı, kopyalarken de *Değiştir*’i seçin.
3. Bu beta yerel (ad hoc) imzalıdır. Developer ID ve Apple noter onayı yoktur. Gatekeeper’ı açık bırakın.
   **Tek uyarı geliştiricinin tanınmamasıysa** ve doğruladığınız kopyaya güveniyorsanız ilk denemeden sonra
   *Sistem Ayarları → Gizlilik ve Güvenlik* bölümünde **Yine de Aç** görünebilir. Bu istisnayı yalnızca
   Perdeon için kullanın. Eski sistemlerde bölüm *Sistem Tercihleri → Güvenlik ve Gizlilik* altındadır.
   Hasar, zararlı yazılım veya kurum engeli varsa durun. [Apple’ın açıklaması](https://support.apple.com/tr-tr/102445)

Standart imleç koruması Erişilebilirlik izni istemez. Yalnızca sıkı imleç korumasını seçtiyseniz bu izni
açın. Sürüm değişince macOS izinleri yeniden değerlendirmenizi isteyebilir. Paylaşmadan önce Dock ve
bildirimler dahil iki ekranı da kontrol edin. macOS’ta iki fiziksel ekranla yansıtma henüz doğrulanmadı.

**Kaldırmak için** oturum açılışında başlatmayı kapatın, menü çubuğundan çıkıp uygulamayı Çöp Sepeti’ne taşıyın.
Ayarlarınız ve posterleriniz `~/Library/Application Support/Perdeon` klasöründe kalır.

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

Doğrudan 0.4.0-beta.1 kurulumunda paketi, `SHA256SUMS.txt` ve `SHA256SUMS.txt.minisig` dosyalarını aynı
sürümden alıp bir klasöre kaydedin. Perdeon’un Ed25519 doğrulama dosyasını (`perdeon.pub`) ayrıca güvenilir
bir kaynaktan alın. Açık anahtarın tamamını geliştiriciyle farklı bir kanaldan karşılaştırın.
Bu klasörde [Minisign](https://jedisct1.github.io/minisign/) ile doğrulayın.

```sh
minisign -Vm SHA256SUMS.txt -p perdeon.pub -x SHA256SUMS.txt.minisig
```

Yalnızca imza geçerliyse **ve** imzalı yorum (`Trusted comment`) tam olarak `perdeon v0.4.0-beta.1` ise
devam edin. Doğrulanmış listede paketinizin adına karşılık gelen tek satırı bulun. Aşağıdaki uygun komutta
indirdiğiniz dosyanın tam adını kullanın. Özetin tamamını karşılaştırın. Eksik dosya, beklenmeyen ad,
yinelenen kayıt, yanlış sürüm veya farklı özet varsa durun.

- Windows PowerShell · `Get-FileHash .\Perdeon-0.4.0-beta.1-windows-x64-setup.exe`
- macOS · `shasum -a 256 Perdeon-0.4.0-beta.1-macos-universal.dmg`
- Linux · `sha256sum perdeon-0.4.0-beta.1-linux-x86_64.tar.gz`

0.3.0-beta.2 listesi yalnızca aktarım hatalarını saptamaya yarar. Bağımsız imzası yoktur.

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
