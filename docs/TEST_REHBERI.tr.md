# Perdeon 0.3.0-rc.1 — Gerçek cihaz test rehberi

0.4.0-beta.1 için [iki ekranla kısa testi](BETA_CHECKLIST.tr.md) kullanın. Aşağıdaki rehber eski test paketleri içindir.

Bu rehber, sürüm adayını gerçek bilgisayarlarda denemek içindir. Test paketleri kurulum yapmaz, yönetici izni istemez ve internete bir şey göndermez.

## Önce bilmeniz gerekenler

- **Günlük kullanılan bir Perdeon kurulumunun olduğu bilgisayarda test yapmayın.** Paket, çalışan bir Perdeon görürse ekran testlerini başlatmaz; yine de o bilgisayar bu testlerin yeri değildir.
- İkinci bir ekran gerekir. Tek ekranla yalnızca 1. aşama anlamlıdır.
- Teste başlamadan ekranlar "Genişlet" (yansıtma kapalı) olmalı ve açık belgeler kaydedilmeli.

## Hangi bilgisayara hangi paket

| Bilgisayar | Paket | Not |
|---|---|---|
| Windows 10 (1607 ve sonrası), Windows 11 | `…-test-windows-x64.zip` | ARM işlemcili Windows 11 bu paketi öykünmeyle çalıştırır |
| Apple Silicon Mac (M1 ve sonrası) | `…-test-macos-arm64.zip` | Elma menüsü > Bu Mac Hakkında: "Çip" yazar |
| Intel Mac | `…-test-macos-x86_64.zip` | Aynı pencerede "İşlemci: Intel" yazar |
| Linux, X11 veya Wayland | `…-test-linux-x86_64.tar.gz` | Oturum türünü kendisi anlar |

Her arşivin yanında bir `.sha256` dosyası vardır. İndirme sağlamsa iki değer aynıdır:

```text
Windows (PowerShell):  Get-FileHash .\Perdeon-….zip
macOS:                 shasum -a 256 Perdeon-….zip
Linux:                 sha256sum -c Perdeon-….tar.gz.sha256
```

## Aşamalar

Her zaman bu sırayla ilerleyin. Bir aşama sorunluysa sonrakine geçmeyin, raporu gönderin.

| Aşama | Dosya | Ekranı değiştirir mi? | Süre |
|---|---|---|---|
| 1 | `1-SALT-OKUNUR-TEST` | **Hayır.** Yalnızca okur; kendi geçici klasörüne ve rapora yazar | 1 dk |
| 2 | `2-EKRAN-DUZENI-TESTI` | **Evet.** Poster, aynalama, bilerek çökertme ve kurtarma denemesi | 2 dk |
| 3 | `3-IMLEC-TESTI` | **Evet.** Poster açar, imleci 10 saniye ana ekranda tutar | 1 dk |
| 4 | Elle yapılan testler (aşağıda) | **Evet.** Uyku, kilit, kablo, kurulum | 15 dk |

2 ve 3, siz `EVET` yazmadan başlamaz.

### 2. aşama başlamadan sağlanan güvenlik

Aşağıdakilerden biri bile sağlanmazsa test hiçbir şeyi değiştirmeden durur:

1. Başka bir Perdeon çalışmıyor.
2. Ekran düzeninin yedeği, Perdeon'dan bağımsız bir araçla alındı ve ekranla karşılaştırıldı.
3. Ayrı bir bekçi süreci hazır. Test penceresi kapansa, program donsa ya da süre dolsa bile düzeni o geri alır.

Yedek, geçici klasöre değil kullanıcı klasörünüze yazılır; bilgisayar yeniden başlasa da durur.

### Ekran bozuk kalırsa

1. 20 saniye bekleyin.
2. `0-KURTARMA` dosyasını çalıştırın. Yalnızca işletim sisteminin kendi araçlarını kullanır, Perdeon bozuk olsa da çalışır.
3. Ekran hiç görünmüyorsa:

| Sistem | Yapılacak |
|---|---|
| Windows | `Windows + P`, sonra "Genişlet". Olmazsa `Windows + Ctrl + Shift + B` |
| macOS | İkinci ekranın kablosunu çıkarın. Olmazsa oturumu kapatıp açın; Perdeon'un düzen değişikliği oturumla birlikte biter |
| Linux | `Ctrl + Alt + F3`, oturum açın, paket klasöründe `./0-KURTARMA.sh`. Geri dönmek için `Ctrl + Alt + F1` ya da `F2` |

## Sisteme göre ayrıntılar

### Windows

1. ZIP'i "Tümünü ayıkla" ile bir klasöre çıkarın. ZIP'in içinden çalıştırmayın.
2. Arşivin SHA-256 özetini güvenilir ayrı bir kanaldan doğrulayın. Kaynak belirsizse veya Windows dosyayı engellerse durun.
3. Mümkünse iki ekranda farklı ölçek kullanın (örneğin %100 ve %150). Poster ikinci ekranı kenarlarıyla tam kaplamalı.
4. Aynalama bağlı ekranların hepsini birden aynalar. Bağlı ama kapalı bir ekran varsa Perdeon aynalamayı reddeder ve adını yazar; bu hata değildir. Dizüstünde kapak kapalıyken iki dış monitörle de deneyin ve sonucu rapora yazın, çünkü Windows'un kapalı paneli nasıl saydığını henüz bilmiyoruz.

### macOS

1. Paketin Apple noter onayı yoktur. Arşivin SHA-256 özetini güvenilir ayrı bir kanaldan doğrulayın. Gatekeeper’ı açık tutun. Bir araca izin verilemiyorsa testi durdurun.
2. İmleç testi izin istemez. İmlecin poster ekranında bir an görünüp hemen geri gelmesi normaldir; orada kalması veya kenarda titremesi hatadır.
3. İkinci ekranın masaüstünde birkaç klasör varken posteri açın. Simgeler posterin üstünde görünmemeli.
4. 3. aşamada imleci poster ekranının alt kenarına doğru da itin. Dock kendi ekranınızda kalmalı.

### Linux: canlı USB ile

Tek bir bilgisayar ve iki ekranla bütün masaüstleri denenebilir. Canlı USB'den açıp "Kurmadan dene" deyin. Diske bir şey yazılmaz, yeniden başlatınca her şey eski haline döner. Raporları kapatmadan önce başka bir USB belleğe kopyalayın.

| Oturum | Örnek canlı sistem | Beklenen |
|---|---|---|
| X11, Cinnamon | Linux Mint | Bütün özellikler |
| Wayland, GNOME | Ubuntu veya Fedora Workstation | Aynalama var. Poster için isteğe bağlı eklenti gerekir. İmleç sınırı yok |
| Wayland, KDE Plasma | Fedora KDE | Poster var. Aynalama Plasma sürümüne bağlı. İmleç sınırı yok |
| Wayland, Sway | Fedora Sway | Poster var. Aynalama ve imleç sınırı yok |
| Wayland, Hyprland | Hyprland içeren bir canlı sistem | Poster ve aynalama var. İmleç sınırı yok |

"Yok" yazan özellikler hata değildir: Wayland ya da o masaüstü buna izin vermez. Test bu durumda Perdeon'un bunu açıkça söyleyip söylemediğine bakar. Sürüme göre ayrıntılı durum: [PLATFORM_MATRIX.md](PLATFORM_MATRIX.md).

## 4. aşama: elle yapılan testler

Yalnızca ilk üç aşama sorunsuz geçtiyse ve bilgisayar **size aitse** yapın. Bu aşamada Perdeon gerçekten kurulur:

| Sistem | Kurulum | Kaldırma |
|---|---|---|
| Windows | `Perdeon-…-windows-x64-setup.exe` | Ayarlar > Uygulamalar |
| macOS | `Perdeon-…-macos-universal.dmg`, sonra Uygulamalar'a sürükleyin | Önce `perdeon uninstall-user`, sonra uygulamayı silin |
| Linux | `perdeon_…_amd64.deb` ya da paketteki `bin/perdeon install-user` | `perdeon uninstall-user`, `.deb` için paket yöneticisi |

Örnek bir poster seçin; kişisel ya da kurumsal görsel kullanmayın.

| No | Yapılacak | Doğru sonuç |
|---|---|---|
| E1 | Tepsi veya menü çubuğu simgesinden Poster, Ayna, Otomatik'e geçin | Her seçim uygulanır, işaret doğru satırdadır |
| E2 | Ekranı kilitleyin, 10 saniye sonra açın. Önce posterdeyken, sonra aynalamadayken | Kilit modu değiştirmez: poster ya da ayna olduğu gibi kalır, posterdeyken imleç ana ekranda serbest |
| E3 | Uykuya alın, uyandırın | Poster ve ekran düzeni aynı |
| E4 | Aynalamada uykuya alın, uyandırın | Ana ekran kullanılabilir, ikinci ekran posterde |
| E5 | Posterdeyken ikinci ekranın kablosunu çekin, 10 saniye sonra takın | Ana ekran kullanılabilir kalır, poster geri gelir |
| E6 | Aynalamadayken kabloyu çekin, takın | Ana ekran eski çözünürlüğünde kalır |
| E7 | Posterdeyken ekran ayarlarından ikinci ekranın yerini değiştirin. Sonra aynalayın ve ekran ayarlarından "Genişlet"i seçin | Perdeon yeni düzene uyar, eskisine döndürmez. "Genişlet" aynalamayı bitirir, poster gelir |
| E8 | Aynalamadayken Perdeon'u görev yöneticisinden sonlandırın, yeniden açın | Yeniden açılınca düzen aynalama öncesine döner. Windows'ta Perdeon kendiliğinden açılmaz, o ana kadar ekranlar aynı görüntüyü gösterir |
| E9 | Aynalamadayken oturumu kapatıp açın | Ekranlar "Genişlet" durumunda açılır |
| E10 | Bir uygulamayı tetikleyici yapın, açıp kapatın | Açılınca aynalar, kapanınca postere döner |
| E11 | Ekran düzenini not edin, ikinci ekranın kablosunu çekip takın, Perdeon'dan çıkın | Çözünürlük, konum ve ana ekran seçimi aynı, ikinci ekran açık |
| E12 | Bilgisayarı yeniden başlatın | Perdeon kendiliğinden açılır, siyah pencere görünmez |
| E13 | Aynalayın, posteri geri getirin, sonra bilgisayarı yeniden başlatın. Ardından ikinci ekranın kablosunu çekip takın | İkisinde de ekranlar "Genişlet" durumunda kalır, aynalama geri gelmez |
| E14 | Perdeon'u kaldırın | Artık açılmaz, ayar dosyanız yerinde kalır |

Sorun görürseniz numarayı, ne beklediğinizi ve ne olduğunu yazın. Fotoğraf gönderecekseniz kişisel bilgi görünmediğinden emin olun.

## Pencere denemesi (10 dakika, terminalsiz)

Bunu bilgisayarla arası iyi olmayan biri yaparsa en değerli sonucu verir. Yardım etmeyin, nerede durakladığını not edin.

| Yapılacak | Beklenen |
|---|---|
| Perdeon simgesine tıklayın | İlk açılışta kurulum gelir. Ayarı olan bilgisayarda ana ekran gelir; kurulum Ayarlar > "Kurulumu yeniden yap" ile açılır |
| Kurulumu tamamlayın | İkinci ekranda poster görünür |
| Ana ekranda "Ekranımı paylaş", sonra "Poster göster" | Karşı ekran sizinkini, sonra yine posteri gösterir |
| "Otomatik geçiş" sayfasında bir uygulama seçin, uygulamayı açıp kapatın | Açılınca paylaşım başlar, kapanınca birkaç saniye içinde poster gelir |
| Pencereyi kapatın, bildirim alanındaki veya menü çubuğundaki simgeden mod değiştirin | Poster kalır, menü çalışır |
| Ayarlar'da "Bilgisayar açılınca Perdeon da açılsın", oturumu kapatıp açın | Poster kendiliğinden gelir |
| macOS: "Fare imleci benim ekranımda kalsın" için istenen izni verin | Perdeon izni kendisi fark eder; izin verilmezse geri kalan her şey çalışır |
| İkinci ekranın kablosunu çıkarıp takın | Pencere durumu anlatır, takınca poster geri gelir |

## Rapor

1, 2 ve 3. aşamalar `raporlar` klasörüne birer `.json` dosyası yazar. Raporda bilgisayar adı, kullanıcı adı, dosya yolu, monitör modeli ve ekran görüntüsü yoktur; ekranlar `display-1`, `display-2` diye geçer.

| Ekranda görünen | Anlamı |
|---|---|
| `[TAMAM]` | Denendi ve doğru çalıştı |
| `[ATLANDI]` | Bu bilgisayarda denenemez ya da soruya yanıt verilmedi. Hata değildir |
| `[SORUN]` | Beklenen olmadı. Raporu gönderin |

## Bir platform ne zaman "doğrulandı" sayılır

- 1, 2 ve 3. aşamalar o sistemde gerçek iki ekranla sorunsuz bitmiş,
- E1–E14 tamamlanmış ya da neden yapılamadığı yazılmış,
- çıkıştan sonraki düzen başlangıçla aynı kalmış olmalıdır.

Sanal ekranla ya da GitHub makinelerinde yapılan testler bu sayıma girmez.
