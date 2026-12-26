# Perdeon — Ekranların, senin kuralların.

> Karşınızdakilere bakan ekranda sizin seçtiğiniz posteri gösterir, kendi ekranınızı yalnızca siz isteyince paylaşır. Linux, Windows ve macOS için. İnternet ve hesap gerektirmez.

[English README](../README.md) · [Mimari](ARCHITECTURE.md) · [Platform Matrisi](PLATFORM_MATRIX.md) · [Kurulum](INSTALLATION.tr.md) · [CLI Referansı](CLI_REFERENCE.md) · [MCP Rehberi](MCP_GUIDE.md) · [Gizlilik ve Güvenlik](PRIVACY_AND_SECURITY.md)

---

## Perdeon'u kullanmak

İki ekran gerekir: çalıştığınız ekran ve başkalarının gördüğü ekran (hasta, müşteri, sınıf, ziyaretçi).

1. Sisteminize uygun paketi kurun ([Kurulum](INSTALLATION.tr.md)) ve **Perdeon**'u diğer programlar gibi açın.
2. İlk açılışta ekranlarınız bulunur ve posterin hangisinde duracağı sorulur. Bir resim veya düz renk seçin.
3. Bundan sonra pencerede üç seçenek vardır:
   - **Poster göster:** Siz çalışırken karşı ekranda posteriniz durur.
   - **Ekranımı paylaş:** Karşı ekran sizinkinin aynısını gösterir.
   - **Otomatik geçiş:** Seçtiğiniz bir uygulama açılınca paylaşım başlar, kapanınca poster geri gelir.

Pencereyi kapatabilirsiniz. Perdeon çalışmayı sürdürür, bildirim alanından veya macOS menü çubuğundan yönetilir.
Hiçbir adım terminal gerektirmez. Aşağıdaki komut satırı ve MCP sunucusu isteyenler içindir.

## Beta durumu

Herkese açık ilk sürüm **0.3.0-beta.1**. *Beta*, temel işlevlerin aşağıda yazan testlerde çalıştığını gösterir.
*Deneysel*, az denendiğini ve bazı şeylerin çalışmayabileceğini gösterir.

| Sistem | Durum | Ne denendi |
|---|---|---|
| Linux X11 | **Beta** | Debian, Ubuntu, Fedora ve Arch üzerinde sanal ekranlar |
| Linux Wayland | **Beta**, daha az işlevle (aşağıda) | Sanal makinede KDE Plasma 6 ve GNOME, diğer masaüstleri konteynerde |
| Windows 11 | **Beta** | İki sanal ekranlı sanal makinede Windows 11 24H2 |
| Windows 10 | **Deneysel** | Hiç çalıştırılmadı |
| macOS, Apple Silicon | **Deneysel** | macOS 27.3 yüklü bir Mac, ikinci ekran benzetimle |
| macOS, Intel | **Deneysel** | Tek ekranlı bir derleme sunucusunda derlendi ve başlatıldı, kimse kullanmadı |

Sanal ekran gerçek monitörün yerini tutmaz. Tam test henüz hiçbir sistemde iki fiziksel monitörle yapılmadı.

## Bilinen sınırlamalar

**Bütün sistemler**
- Paketlerde Microsoft veya Apple imzası yok. Windows ve macOS ilk açılıştan önce uyarır. Ne yapacağınız
  [Kurulum](INSTALLATION.tr.md) sayfasında yazıyor.
- Perdeon kendini güncellemez.
- Ekran okuyucular pencereyi henüz görmüyor. Klavye her yerde çalışır.
- Ekran paylaşılırken Perdeon çökerse ekranlar, Perdeon yeniden başlayana kadar aynı görüntüde kalabilir.

**Linux Wayland**
- İmleç poster ekranından uzak tutulamaz. Wayland buna izin vermez.
- GNOME posteri yalnızca birlikte gelen eklentiyle gösterir.
- KDE Plasma ekranı yalnızca `kscreen-doctor` aynalama yapabiliyorsa paylaşır (6.8.4 yapabilir, 6.3.6 yapamaz).
- Sway ve benzeri masaüstleri posteri gösterir ama ekranı paylaşamaz. Hyprland ikisini de yapar.
- Wayland üzerindeki Cinnamon ikisini de yapamaz. X11 oturumunu kullanın.

**Windows**
- Paylaşım yalnızca bağlı bütün ekranlarla birlikte çalışır. Biri kapalıysa veya poster ekranı değilse reddedilir.
- Windows, çöken Perdeon'u yeniden başlatmaz. `Windows + P`, ardından *Genişlet* aynalamayı elle bitirir.
- Paylaşım bitmeden kapatılan bir TV yeniden açılınca Windows aynalamayı geri getirebilir.

**macOS**
- İmleç geri alınmadan önce posterin üzerinde bir an görünebilir. Gelişmiş ayarlardaki daha sıkı koruma bir izin
  ister ve macOS bu izni her Perdeon güncellemesinde unutur.
- Poster ekranı sizinkinin altında dizilmişse macOS Dock'u oraya, posterin arkasına taşır. Ekranı yana veya üste dizin.
- Servis sürekli olarak bir işlemci çekirdeğinin yaklaşık %2-3'ünü kullanır.
- Ekran paylaşımı iki gerçek ekranlı bir Mac'te denenmedi.

Daha seyrek durumlar [değişiklik günlüğünde](../CHANGELOG.md#known-limits) ve [bekleyen işlerde](BACKLOG.md) yazıyor.

## Temel Özellikler

- **Poster Perde Modu:** Seçili ikincil ekranlarda yüksek çözünürlüklü arka plan görseli, düz renk ve isteğe bağlı saydam logo gösterir; odak çalmaz. **Standart** (duvar kağıdı perdesi) ve **Sıkı** (pencerelerin üstünde + sızan pencere tahliyesi) koruma modlarını destekler; arka planda non-blocking görsel hazırlama sayesinde geçişlerde pencere parlaması yaşanmaz.
- **Dinamik Aynalama ve Otomasyon:** Belirlenen uygulamalar açıldığında, harici oturum sinyali geldiğinde veya zamanlama/kural motoru tetiklendiğinde birincil ekranı otomatik aynalar; belirlenen gecikme süresi (`grace_ms`) sonunda ikincil ekranı tekrar yüksek çözünürlüklü poster moduna döndürür.
- **Akıllı İmleç Kısıtlama:** 3+ monitörlü çalışma masalarında çalışma ekranlarını serbest bırakırken yalnızca poster ekranlarını engeller (`block_poster_outputs`, `primary_only`, `disabled`). Linux X11'de tek yönlü XFixes 5 bariyerleri + dokunmatik ekran `EnterNotify` koruması, Windows'ta `ClipCursor` + `Shell_NotifyIconW` sistem tepsisi, macOS'ta ana iş parçacığı `NSApplication` + `NSStatusItem` + izin gerektirmeyen imleç geri getirme (isteğe bağlı olarak Erişilebilirlik izniyle `CGEventTap`) kullanır; Wayland'da küresel imleç kısıtlamanın desteklenmediğini dürüstçe raporlar.
- **Güvenli Kurtarma ve Yapılandırma:** Başarısız geçişlerde tam geri alma, çökme/SIGKILL sonrası `state.json` kurtarma, uyku/uyanma/kilit yönetimi, yorum koruyan atomik `toml_edit` kaydı, `.bak` rollback ve bozuk config karantinası sunar.
- **Yapay Zekâya Bağımlı Değil, Yapay Zekâ Dostu:** İnternet, bulut hesabı veya LLM olmadan tam işlevsel çalışır. Ortak kontrol API'si üzerinden yerel **GUI**, makine okunabilir **`--json` CLI**, Draft 2020-12 JSON Schema, isteğe bağlı yerel **`stdio` MCP sunucusu** (`perdeon mcp`, 26 araç) ve yeniden kullanılabilir ajan yeteneği ([`skills/perdeon/SKILL.md`](../skills/perdeon/SKILL.md)) sağlar.

## Komut satırıyla hızlı başlangıç

```bash
# Derle (Rust 1.80+)
cargo build --release --locked

# Monitörleri ve platform yeteneklerini sorgula
./target/release/perdeon displays
./target/release/perdeon capabilities

# Pencereyi aç ve arka plan servisini başlat
./target/release/perdeon

# Yalnızca pencereyi aç
./target/release/perdeon settings

# GUI olmadan CLI ile ayarla (önce dry-run ile farkı gör)
./target/release/perdeon poster set --outputs HDMI-1 --background ~/Pictures/poster.png --dry-run
./target/release/perdeon poster set --outputs HDMI-1 --background ~/Pictures/poster.png
./target/release/perdeon trigger add remmina --grace-ms 3000

# Kullanıcı bazlı kurulum (mevcut config.toml dosyasını asla ezmez)
./target/release/perdeon install-user
```

## Kişisel Verilerin Korunması

Kişisel yapılandırmalar, poster görselleri ve logolar yalnızca işletim sisteminin standart kullanıcı dizinlerinde tutulur (Linux `~/.config/perdeon`, Windows `%APPDATA%\Perdeon`, macOS `~/Library/Application Support/Perdeon`). Kurulum, güncelleme ve kaldırma işlemleri kullanıcı dosyalarını varsayılan olarak silmez. Detaylar için [`docs/CONFIG_MIGRATION.md`](CONFIG_MIGRATION.md).

## Lisans

**MIT** ([`LICENSE-MIT`](../LICENSE-MIT)) veya **Apache-2.0** ([`LICENSE-APACHE`](../LICENSE-APACHE)) çift lisansı ile yayımlanır. Üçüncü taraf lisans bildirimleri için [`THIRD_PARTY_LICENSES.md`](../THIRD_PARTY_LICENSES.md).
