use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    English,
    Turkish,
}

impl Language {
    pub fn code(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Turkish => "tr",
        }
    }

    pub fn from_code(code: &str) -> Self {
        match code {
            "tr" => Self::Turkish,
            _ => Self::English,
        }
    }
}

/// Translate a stable English UI key into the selected language.
/// English is the canonical catalog; missing Turkish entries fail visibly in tests.
pub fn translate(key: &str, language: Language) -> &str {
    match language {
        Language::English => key,
        Language::Turkish => TRANSLATIONS_TR.get(key).copied().unwrap_or(key),
    }
}

static TRANSLATIONS_TR: std::sync::LazyLock<HashMap<&'static str, &'static str>> =
    std::sync::LazyLock::new(|| {
        let mut m = HashMap::new();

        // Navigation and common actions
        for (en, tr) in [
            ("MacMaid", "MacMaid"),
            ("Smart Clean", "Akıllı Temizlik"),
            ("App Uninstaller", "Uygulama Kaldırıcı"),
            ("Project Purge", "Proje Temizliği"),
            ("Developer Storage", "Geliştirici Alanı"),
            ("Memory & CPU", "Bellek ve CPU"),
            ("Storage Treemap", "Depolama Haritası"),
            ("Duplicate Finder", "Kopya Dosyalar"),
            ("Large & Old Files", "Büyük ve Eski Dosyalar"),
            ("Smart Downloads", "Akıllı İndirmeler"),
            ("Health & Doctor", "Sistem Sağlığı"),
            ("Browser Privacy", "Tarayıcı Gizliliği"),
            ("History & Recovery", "İşlem Geçmişi"),
            ("Settings", "Ayarlar"),
            ("Cleanup", "Temizlik"),
            ("Tools", "Araçlar"),
            ("System", "Sistem"),
            ("Ready", "Hazır"),
            ("Scan", "Tara"),
            ("Scan Now", "Şimdi Tara"),
            ("Scanning...", "Taranıyor..."),
            ("Scanning storage...", "Depolama taranıyor..."),
            ("Scanning User Caches", "Kullanıcı önbellekleri taranıyor"),
            ("Scanning Logs & Diagnostics", "Günlükler ve tanılama taranıyor"),
            ("Scanning Saved Application State", "Kaydedilmiş uygulama durumu taranıyor"),
            ("Scanning Browser Caches", "Tarayıcı önbellekleri taranıyor"),
            ("Scanning Installer Files", "Yükleyici dosyaları taranıyor"),
            ("Scanning Developer Tools", "Geliştirici araçları taranıyor"),
            ("Scanning Trash", "Çöp sepeti taranıyor"),
            ("Scanning Temporary Files", "Geçici dosyalar taranıyor"),
            ("Scan Complete", "Tarama tamamlandı"),
            ("Browsers", "Tarayıcılar"),
            ("Downloads and Desktop", "İndirilenler ve Masaüstü"),
            ("Xcode, Cargo, Node, etc.", "Xcode, Cargo, Node vb."),
            ("Finding project folders", "Proje klasörleri bulunuyor"),
            ("Measuring project artifacts", "Proje çıktıları ölçülüyor"),
            ("folders", "klasör"),
            ("entries", "girdi"),
            ("Refresh", "Yenile"),
            ("Cancel", "İptal"),
            ("Close", "Kapat"),
            ("Dismiss", "Kapat"),
            ("Apply", "Uygula"),
            ("Authorize & Execute", "Yetkilendir ve Çalıştır"),
            ("Select All", "Tümünü Seç"),
            ("Deselect All", "Seçimi Kaldır"),
            ("Move to Trash", "Çöp Sepetine Taşı"),
            ("Reveal in Finder", "Finder'da Göster"),
            ("Clean", "Temizle"),
            ("Remove", "Kaldır"),
            ("Restore", "Geri Yükle"),
            ("Uninstall Application", "Uygulamayı Kaldır"),
            ("Stop", "Durdur"),
            ("Force Stop", "Zorla Durdur"),
            ("Check for Updates", "Güncellemeleri Denetle"),
            ("Open Release Page", "Sürüm Sayfasını Aç"),
            ("Age threshold", "Yaş sınırı"),
            ("days", "gün"),
            ("All Subtabs Selected", "Tüm Sekmelerde Seçilenler"),
            ("Move Selected to Trash", "Seçilenleri Çöp Sepetine Taşı"),
            ("Local Processing", "Yerel İşleme"),
            ("Scans and cleanup run locally on this Mac.", "Taramalar ve temizlik bu Mac'te yerel olarak çalışır."),
            ("Update checks and opening the release page need network access, and only run when you start them.", "Güncelleme denetimleri ve sürüm sayfasını açma ağ erişimi gerektirir; yalnızca siz başlattığınızda çalışır."),
            ("No changes were made.", "Hiçbir değişiklik yapılmadı."),
            ("Operation completed.", "İşlem tamamlandı."),
            (
                "An operation is running. MacMaid will close when it finishes.",
                "Bir işlem sürüyor. MacMaid işlem bittiğinde kapanacak.",
            ),
            ("Operation completed with warnings.", "İşlem uyarılarla tamamlandı."),
            ("Failed", "Başarısız"),
            ("Skipped", "Atlandı"),
            ("Protected", "Korumalı"),
            ("Search", "Ara"),
            ("Min Size", "En Az Boyut"),
            ("Age", "Yaş"),
            ("Any Time", "Her Zaman"),
            ("days", "gün"),
            ("files", "dosya"),
            ("items", "öğe"),
            ("processes", "süreç"),
            ("reclaimed", "geri kazanıldı"),
            ("moved to Trash", "çöp sepetine taşındı"),
            ("selected", "seçildi"),
            ("Total", "Toplam"),
            ("Path", "Yol"),
            ("Size", "Boyut"),
            ("Status", "Durum"),
            ("Action", "İşlem"),
            ("Name", "Ad"),
            ("Version", "Sürüm"),
            ("Warning", "Uyarı"),
            ("Notice", "Bildirim"),
            ("OK", "Tamam"),
            ("Back", "Geri"),
            ("Profile", "Profil"),
            ("Safe", "Güvenli"),
            ("Deep", "Derin"),
            ("Developer", "Geliştirici"),
            ("Aggressive", "Agresif"),
            ("Include Trash", "Çöp Sepetini Dahil Et"),
            ("System Temp", "Sistem Geçici Dosyaları"),
            ("No items were selected.", "Hiçbir öğe seçilmedi."),
            ("Scan failed.", "Tarama başarısız oldu."),
            ("Loading...", "Yükleniyor..."),
            ("Cancelled.", "İptal edildi."),
            ("Search...", "Ara..."),
            ("Group by App", "Uygulamaya Göre Grupla"),
            ("All", "Tümü"),
            ("High Memory", "Yüksek Bellek"),
            ("Applications", "Uygulamalar"),
            ("Developer Tools", "Geliştirici Araçları"),
            ("System Processes", "Sistem Süreçleri"),
            ("Flutter / Dart", "Flutter / Dart"),
            ("Resident Memory (RSS)", "Yerleşik Bellek (RSS)"),
            ("CPU", "CPU"),
            ("Growth", "Artış"),
            ("Application", "Uygulama"),
            ("PID", "PID"),
            ("Terminate", "Sonlandır"),
            ("Send SIGTERM", "SIGTERM Gönder"),
            ("Send SIGKILL", "SIGKILL Gönder"),
            ("Visualize disk space with a responsive, squarified treemap.", "Disk alanını duyarlı ve orantılı bir ağaç haritasıyla görselleştirin."),
            ("Double-click a folder to open it.", "Bir klasörü açmak için çift tıklayın."),
            ("Hover over an item to inspect it.", "İncelemek için bir öğenin üzerine gelin."),
            ("No storage data yet.", "Henüz depolama verisi yok."),
            ("Partial total", "Kısmi toplam"),
            ("Subtotal", "Ara toplam"),
            ("Measuring…", "Ölçülüyor…"),
            ("Folder sizes include their subfolders. Each listing counts shared hard links once, so tiles are shares of this folder and are not a guarantee of reclaimable space.", "Klasör boyutları alt klasörlerini içerir. Her liste paylaşılan sabit bağlantıları bir kez sayar; bu nedenle kutular bu klasördeki paylardır ve geri kazanılabilir alan garantisi değildir."),
            ("Partial", "Kısmi"),
            ("Not measured", "Ölçülemedi"),
            ("Also in this folder", "Bu klasördeki diğer öğeler"),
            ("Entries without a drawn rectangle are listed here.", "Çizilmeyen öğeler burada listelenir."),
            ("No file sizes to draw yet. Open a folder from the list below.", "Henüz çizilecek dosya boyutu yok. Aşağıdaki listeden bir klasör açın."),
            ("Scan Home", "Ana Dizini Tara"),
            ("Scan Current", "Mevcut Dizini Tara"),
            ("Scanning home directory...", "Ana dizin taranıyor..."),
            ("Time Machine APFS Local Snapshots", "Time Machine APFS Yerel Anlık Görüntüleri"),
            ("Target", "Hedef"),
            ("Thin Snapshots", "Anlık Görüntüleri Azalt"),
            ("No local APFS snapshots found on the root volume.", "Kök birimde yerel APFS anlık görüntüsü bulunamadı."),
            ("System Health", "Sistem Sağlığı"),
            ("Run Diagnostics", "Tanılamayı Çalıştır"),
            ("Click Run Diagnostics to inspect macOS capabilities.", "macOS yeteneklerini incelemek için Tanılamayı Çalıştır'a tıklayın."),
            ("Full Disk Access", "Tam Disk Erişimi"),
            ("Homebrew", "Homebrew"),
            ("Git", "Git"),
            ("Architecture", "Mimari"),
            ("Available Disk Space", "Kullanılabilir Disk Alanı"),
            ("Software Updates", "Yazılım Güncellemeleri"),
            ("Installation Channel", "Kurulum Kanalı"),
            ("Installed", "Yüklü"),
            ("You are running the latest version.", "En güncel sürümü kullanıyorsunuz."),
            ("Update available", "Güncelleme mevcut"),
            ("Could not check for updates.", "Güncellemeler denetlenemedi."),
            ("General", "Genel"),
            ("Appearance", "Görünüm"),
            ("Dark", "Koyu"),
            ("Light", "Açık"),
            ("Safety Whitelist", "Güvenli Liste"),
            ("Protected paths are excluded from every cleanup scan.", "Korumalı yollar tüm temizlik taramalarından hariç tutulur."),
            ("Add Rule", "Kural Ekle"),
            ("No custom whitelist rules configured.", "Özel güvenli liste kuralı yapılandırılmamış."),
            ("Whitelist rule", "Güvenli liste kuralı"),
            ("Protection", "Koruma"),
            ("Application Removal", "Uygulama Kaldırma"),
            ("Refresh Applications", "Uygulamaları Yenile"),
            ("Scanning installed applications...", "Yüklü uygulamalar taranıyor..."),
            ("No applications found.", "Uygulama bulunamadı."),
            ("Select an application to inspect its bundle and related files.", "Paketini ve ilgili dosyalarını incelemek için bir uygulama seçin."),
            ("Components & Leftovers", "Bileşenler ve Artıklar"),
            ("No related components were found.", "İlgili bileşen bulunamadı."),
            ("This application is currently running. Close it before uninstalling.", "Bu uygulama şu anda çalışıyor. Kaldırmadan önce kapatın."),
            ("Homebrew", "Homebrew"),
            ("App Store", "App Store"),
            ("Package", "Paket"),
            ("Unverified", "Doğrulanamadı"),
            ("User-installed", "Kullanıcı kurulumu"),
            ("Uninstall with Homebrew", "Homebrew ile kaldır"),
            (
                "Managed by Homebrew. The reviewed uninstall is permanent and runs",
                "Homebrew tarafından yönetiliyor. İncelenen kaldırma kalıcıdır ve şunu çalıştırır",
            ),
            ("Installed by the package", "Şu paket tarafından kuruldu"),
            (
                "macOS has no supported uninstall for a pkg receipt, so MacMaid will not remove it behind the package manager's back.",
                "macOS'un pkg kaydı için desteklediği bir kaldırma yok; bu nedenle MacMaid paket yöneticisinin arkasından kaldırmaz.",
            ),
            (
                "MacMaid could not verify how this application was installed, so removal is unavailable.",
                "MacMaid bu uygulamanın nasıl kurulduğunu doğrulayamadığı için kaldırma kullanılamıyor.",
            ),
            (
                "The bundle and selected leftovers move to Trash and remain recoverable.",
                "Uygulama ve seçilen kalıntılar Çöp Sepetine taşınır ve geri yüklenebilir.",
            ),
            ("Watching", "İzleniyor"),
            ("min left", "dk kaldı"),
            ("min", "dk"),
            ("Collecting", "Toplanıyor"),
            ("Stable", "Sabit"),
            ("Growing", "Büyüyor"),
            ("10-minute growth", "10 dakikalık büyüme"),
            ("Parent application", "Üst uygulama"),
            ("None", "Yok"),
            (
                "Select a process to see its parent application and ten-minute history.",
                "Üst uygulamayı ve on dakikalık geçmişi görmek için bir süreç seçin.",
            ),
            ("Measurement window", "Ölçüm penceresi"),
            ("Executable", "Yürütülebilir dosya"),
            ("High memory", "Yüksek bellek"),
            ("Other", "Diğer"),
            ("RSS", "RSS"),
            ("process", "süreç"),
            (
                "10-minute window complete",
                "10 dakikalık pencere tamamlandı",
            ),
            ("User data", "Kullanıcı verisi"),
            ("Safe cache", "Güvenli önbellek"),
            ("Project Build Artifacts", "Proje Derleme Çıktıları"),
            ("Scan Projects", "Projeleri Tara"),
            ("Scanning project build artifacts...", "Proje derleme çıktıları taranıyor..."),
            ("No project build artifacts found.", "Proje derleme çıktısı bulunamadı."),
            ("Purge to Trash", "Çöpe Taşı"),
            ("Only generated artifacts with a valid project marker are shown.", "Yalnızca geçerli bir proje işaretçisine sahip üretilmiş çıktılar gösterilir."),
            ("Your home folder is searched recursively. Library, hidden folders and app bundles are skipped, and generated artifact contents are not searched for nested projects. macOS controls folder access: it may ask for Desktop or Documents access, and a folder it refuses to open is omitted instead of guessed at. Root access is never used.", "Ana klasörünüz özyinelemeli olarak taranır. Library, gizli klasörler ve uygulama paketleri atlanır; üretilmiş çıktıların içeriği iç içe projeler için taranmaz. Klasör erişimini macOS denetler: Masaüstü veya Belgeler erişimi isteyebilir ve açmayı reddettiği klasör tahmin edilmek yerine sonuçtan çıkarılır. Root erişimi hiçbir zaman kullanılmaz."),
            ("Developer Caches", "Geliştirici Önbellekleri"),
            ("Scan Developer Storage", "Geliştirici Alanını Tara"),
            ("Scanning developer caches...", "Geliştirici önbellekleri taranıyor..."),
            ("No developer caches found.", "Geliştirici önbelleği bulunamadı."),
            ("Managed cache", "Yönetilen önbellek"),
            ("Large & Old Files", "Büyük ve Eski Dosyalar"),
            ("Scan Large Files", "Büyük Dosyaları Tara"),
            ("Scanning large files...", "Büyük dosyalar taranıyor..."),
            ("No large files found.", "Büyük dosya bulunamadı."),
            ("Selected files are moved to Trash and remain recoverable.", "Seçilen dosyalar Çöp Sepetine taşınır ve geri yüklenebilir."),
            ("Duplicate Finder", "Kopya Dosyalar"),
            ("Find Duplicates", "Kopyaları Bul"),
            ("Scanning duplicate files...", "Kopya dosyalar taranıyor..."),
            ("Reading duplicate candidates...", "Kopya adayları okunuyor..."),
            ("Hashing duplicate candidates...", "Kopya adaylarının özeti hesaplanıyor..."),
            ("No duplicates found.", "Kopya dosya bulunamadı."),
            ("Select Duplicates (Auto)", "Kopyaları Seç (Otomatik)"),
            ("At least one copy in every group is preserved.", "Her grupta en az bir kopya korunur."),
            ("Original", "Orijinal"),
            ("Copy", "Kopya"),
            ("Kept copy", "Korunacak kopya"),
            ("Duplicate waste", "Kopya israfı"),
            ("Smart Downloads", "Akıllı İndirmeler"),
            ("Scan Downloads", "İndirilenleri Tara"),
            ("Scanning Downloads...", "İndirilenler taranıyor..."),
            ("No files in this category.", "Bu kategoride dosya yok."),
            ("Select Safe Cleanable", "Güvenli Temizlenebilirleri Seç"),
            ("Installers", "Yükleyiciler"),
            ("Archives", "Arşivler"),
            ("Incomplete", "Tamamlanmamış"),
            ("Duplicates", "Kopyalar"),
            ("Installers (.dmg, .pkg)", "Yükleyiciler (.dmg, .pkg)"),
            ("Archives (.zip, .tar)", "Arşivler (.zip, .tar)"),
            ("Incomplete (.crdownload)", "Tamamlanmamış (.crdownload)"),
            ("Duplicates (file (1).ext)", "Kopyalar (dosya (1).uzantı)"),
            ("Browser Storage", "Tarayıcı Depolaması"),
            ("Inspect Browsers", "Tarayıcıları İncele"),
            ("Clean Browser Caches", "Tarayıcı Önbelleklerini Temizle"),
            ("Scanning browser storage...", "Tarayıcı depolaması taranıyor..."),
            ("Disposable cache", "Geçici önbellek"),
            ("Protected site data", "Korumalı site verisi"),
            ("Cookies, sessions, history and site data are never selected.", "Çerezler, oturumlar, geçmiş ve site verileri hiçbir zaman seçilmez."),
            ("History", "Geçmiş"),
            ("Operation History", "İşlem Geçmişi"),
            ("Restorable Trash only", "Yalnızca geri yüklenebilir çöp öğeleri"),
            ("No restorable items found.", "Geri yüklenebilir öğe bulunamadı."),
            ("No recorded history.", "Kayıtlı geçmiş yok."),
            ("Date", "Tarih"),
            ("Original Location", "Orijinal Konum"),
            ("Emptied", "Çöp Boşaltıldı"),
            ("Review", "İnceleme"),
            ("Safety Review", "Güvenlik İncelemesi"),
            ("Review the exact targets before authorizing.", "Yetkilendirmeden önce hedefleri inceleyin."),
            ("Estimated size is not a guarantee of reclaimed space.", "Tahmini boyut, geri kazanılacak alanın garantisi değildir."),
            ("I explicitly authorize deletion of the selected user data and preferences.", "Seçilen kullanıcı verilerinin ve tercihlerinin silinmesini açıkça yetkilendiriyorum."),
            ("A review token is required.", "İnceleme jetonu gerekli."),
            ("Review expired or changed. Scan again.", "İnceleme süresi doldu veya değişti. Yeniden tarayın."),
            ("Completed", "Tamamlandı"),
            ("Could not save settings.", "Ayarlar kaydedilemedi."),
            ("Evidence-based macOS health checks and local snapshot management.", "Kanıta dayalı macOS sağlık kontrolleri ve yerel anlık görüntü yönetimi."),
            ("Inspect process memory, sustained growth and terminate only what you reviewed.", "Süreç belleğini ve kalıcı artışı inceleyin; yalnızca gözden geçirdiğiniz süreçleri sonlandırın."),
            ("Installers, archives, incomplete files and duplicates are reviewed before removal.", "Yükleyiciler, arşivler, tamamlanmamış dosyalar ve kopyalar kaldırılmadan önce incelenir."),
            ("Language", "Dil"),
            ("No items found.", "Öğe bulunamadı."),
            ("No items scanned yet.", "Henüz öğe taranmadı."),
            ("No processes found.", "Süreç bulunamadı."),
            ("Operation failed.", "İşlem başarısız oldu."),
            ("Reclaim rebuildable caches without deleting runtimes, tools or project sources.", "Çalışma ortamlarını, araçları veya proje kaynaklarını silmeden yeniden oluşturulabilir önbellekleri geri kazanın."),
            ("Remove an application together with the exact related files it owns.", "Bir uygulamayı sahip olduğu tam ilgili dosyalarla birlikte kaldırın."),
            ("Restored", "Geri yüklendi"),
            ("Review caches, logs and rebuildable files before removing anything.", "Herhangi bir şeyi kaldırmadan önce önbellekleri, günlükleri ve yeniden oluşturulabilir dosyaları inceleyin."),
            ("Review every operation and restore items that are still in Trash.", "Her işlemi inceleyin ve hâlâ Çöp Sepetinde olan öğeleri geri yükleyin."),
            ("Moderate", "Orta"),
            ("macOS Version", "macOS Sürümü"),
            ("System Architecture", "Sistem Mimarisi"),
            ("Homebrew Package Manager", "Homebrew Paket Yöneticisi"),
            ("Git Version Control", "Git Sürüm Kontrolü"),
            ("Granted", "İzin verildi"),
            ("Not granted", "İzin verilmedi"),
            ("Not installed", "Yüklü değil"),
            ("Missing", "Eksik"),
            ("Permanent delete", "Kalıcı silme"),
            ("Permanent delete contents", "İçeriği kalıcı olarak sil"),
            ("Manager command", "Yönetici komutu"),
            ("Manual cache fallback", "Manuel önbellek alternatifi"),
            ("Homebrew Cask uninstall", "Homebrew Cask ile kaldır"),
            ("Clean directory contents", "Dizin içeriğini temizle"),
            ("Owning manager command", "Sahip yönetici komutu"),
            ("User caches", "Kullanıcı önbellekleri"),
            ("Browser caches", "Tarayıcı önbellekleri"),
            ("Application caches", "Uygulama önbellekleri"),
            ("Logs & diagnostics", "Günlükler ve tanılamalar"),
            ("Developer tools", "Geliştirici araçları"),
            ("Package-manager caches", "Paket yöneticisi önbellekleri"),
            ("Temporary files", "Geçici dosyalar"),
            ("Trash", "Çöp Sepeti"),
            ("Installer files", "Yükleyici dosyaları"),
            ("Diagnostic Reports", "Tanılama Raporları"),
            ("Information only", "Yalnızca bilgi"),
            ("Unattached disks", "Bağlı olmayan diskler"),
            (
                "Some runtime files could not be read; the size shown is a lower bound.",
                "Bazı çalışma ortamı dosyaları okunamadı; gösterilen boyut alt sınırdır.",
            ),
            // Container runtimes (Developer Storage, information only)
            ("Container Runtimes", "Konteyner Çalışma Ortamları"),
            (
                "Runtime data is managed by its own tool and is never cleaned here.",
                "Çalışma ortamı verileri kendi aracı tarafından yönetilir ve burada asla temizlenmez.",
            ),
            ("Docker Desktop", "Docker Desktop"),
            ("OrbStack", "OrbStack"),
            ("Colima", "Colima"),
            ("Lima", "Lima"),
            ("Running", "Çalışıyor"),
            ("Stopped", "Durduruldu"),
            ("Images", "İmajlar"),
            ("Containers", "Konteynerler"),
            ("Local Volumes", "Yerel Birimler"),
            ("Build Cache", "Derleme Önbelleği"),
            ("reclaimable", "geri kazanılabilir"),
            (
                "Docker engine is not running; showing disk usage only.",
                "Docker motoru çalışmıyor; yalnızca disk kullanımı gösteriliyor.",
            ),
            (
                "Docker CLI not found; showing disk usage only.",
                "Docker komut satırı aracı bulunamadı; yalnızca disk kullanımı gösteriliyor.",
            ),
            (
                "Docker did not return readable usage; showing disk usage only.",
                "Docker okunabilir bir kullanım bilgisi döndürmedi; yalnızca disk kullanımı gösteriliyor.",
            ),
            ("Cache", "Önbellek"),
            ("Logs", "Günlükler"),
            ("Saved State", "Kaydedilmiş Durum"),
            ("Preferences", "Tercihler"),
            ("Application Support", "Uygulama Desteği"),
            ("Container", "Konteyner"),
            ("HTTP Storage", "HTTP Depolaması"),
            ("Operation", "İşlem"),
            ("Error", "Hata"),
            ("Mac Cleaner", "Mac Temizleyici"),
            ("Mac Storage", "Mac Depolaması"),
            ("Free", "Boş"),
            ("Used", "Kullanılan"),
            ("Total", "Toplam"),
            ("Reveal in Finder", "Finder'da Göster"),
            ("Show in Finder", "Finder'da Göster"),
            ("Safety Review", "Güvenlik İncelemesi"),
            ("Reversible via Trash", "Çöp Sepetinden Geri Alınabilir"),
            ("Permanent Action", "Kalıcı İşlem"),
            ("Process Signal", "İşlem Sinyali"),
            (
                "Re-read every target before authorizing. Single-use token validates exact targets at execution.",
                "Onaylamadan önce tüm hedefleri kontrol edin. Tek kullanımlık jeton çalıştırma anında hedefleri yeniden doğrular.",
            ),
            ("Token active", "Jeton etkin"),
            (
                "Token expired — stage again",
                "Jetonun süresi doldu — yeniden hazırlayın",
            ),
            ("App closure required", "Uygulamanın kapatılması gerekir"),
            ("Extra opt-in needed", "Ek onay gerekli"),
            ("Authorization Summary", "Onay Özeti"),
            ("Targets", "Hedefler"),
            ("Estimated Reclaim", "Tahmini Kazanım"),
            ("Recovery Mode", "Kurtarma Modu"),
            (
                "Pressing Enter will not authorize deletion. Click Authorize & Execute explicitly.",
                "Enter tuşu silmeyi onaylamaz. Açıkça Onayla ve Çalıştır'a tıklayın.",
            ),
            ("Smart Scan", "Akıllı Tarama"),
            ("Scanning", "Taranıyor"),
            ("Ready to Scan", "Taramaya Hazır"),
            ("Found Recoverable Space", "Geri Kazanılabilir Alan Bulundu"),
            ("Select Safe Cleanup", "Güvenli Temizliği Seç"),
            ("Select All Items", "Tüm Öğeleri Seç"),
            ("Deselect All", "Seçimi Temizle"),
            ("Reclaimable", "Geri Kazanılabilir"),
            (
                "Only verified disposable caches",
                "Yalnızca doğrulanmış tek kullanımlık önbellekler",
            ),
            (
                "Adds removable app & build caches",
                "Kaldırılabilir uygulama ve derleme önbelleklerini ekler",
            ),
            (
                "Includes Xcode/Docker/Homebrew caches",
                "Xcode/Docker/Homebrew önbelleklerini kapsar",
            ),
            ("Trash-First Recovery", "Önce Çöp Sepeti"),
            (
                "Symlink & Ownership Verified",
                "Sembolik Bağ ve Sahiplik Doğrulandı",
            ),
            ("System Integrity Preserved", "Sistem Bütünlüğü Korundu"),
            ("All categories", "Tüm kategoriler"),
            ("Items", "Öğeler"),
            ("Expand", "Genişlet"),
            ("Collapse", "Daralt"),
            ("Low risk", "Düşük risk"),
            ("Moderate risk", "Orta risk"),
            ("High risk", "Yüksek risk"),
            ("Scan Browsers", "Tarayıcıları Tara"),
            ("Cookies Preserved", "Çerezler Korundu"),
            (
                "Passwords & Bookmarks Untouched",
                "Parolalar ve Yer İmleri Dokunulmadı",
            ),
            ("Caches Only", "Yalnızca Önbellekler"),
            ("Disposable caches", "Tek kullanımlık önbellekler"),
            (
                "Protected personal data (excluded)",
                "Korumalı kişisel veriler (hariç tutuldu)",
            ),
            ("Browser running", "Tarayıcı çalışıyor"),
            ("Browser closed", "Tarayıcı kapalı"),
            (
                "Close browser before cleaning",
                "Temizlemeden önce tarayıcıyı kapatın",
            ),
            ("Recent Operations", "Son İşlemler"),
            ("Volume Space", "Birim Alanı"),
            ("Memory Load", "Bellek Yükü"),
            ("System Health", "Sistem Sağlığı"),
            ("Diagnostic Snapshot", "Tanılama Anlık Görüntüsü"),
            (
                "Xcode & Simulator Caches",
                "Xcode ve Simülatör Önbellekleri",
            ),
            (
                "Toolchain & Build Caches",
                "Araç Zinciri ve Derleme Önbellekleri",
            ),
            ("Review Carefully", "Dikkatle İncele"),
            (
                "Always Verify Before Deleting",
                "Silmeden Önce Her Zaman Doğrulayın",
            ),
            (
                "Dependency & Build Artifacts",
                "Bağımlılık ve Derleme Çıktıları",
            ),
            ("Source Code Untouched", "Kaynak Kodu Dokunulmaz"),
            ("Marker Verified", "İşaretçi Doğrulandı"),
            ("Selected artifacts", "Seçili çıktılar"),
            (
                "Protected macOS Services Locked",
                "Korumalı macOS Servisleri Kilitli",
            ),
            (
                "PID Reuse Guard Active",
                "PID Yeniden Kullanım Koruması Etkin",
            ),
            ("Graceful SIGTERM Only", "Yalnızca Nazik SIGTERM"),
            ("Process details", "İşlem ayrıntıları"),
            (
                "Loading application components…",
                "Uygulama bileşenleri yükleniyor…",
            ),
            ("Installed apps", "Yüklü uygulamalar"),
            ("Ownership status", "Sahiplik durumu"),
            ("Manager-backed", "Paket yöneticisi doğrulandı"),
            ("Manual removal", "Manuel kaldırma"),
            ("Size-First SHA-256 Hashing", "Önce Boyut, Sonra SHA-256 Özeti"),
            (
                "Always Keeps At Least One Copy",
                "Her Zaman En Az Bir Kopyayı Korur",
            ),
            (
                "Trash Recovery Available",
                "Çöp Sepetinden Kurtarma Etkin",
            ),
            ("Copies", "Kopya"),
            ("Reclaimable Savings", "Geri Kazanılabilir Tasarruf"),
            ("Protected Bundles Excluded", "Korumalı Paketler Hariç Tutuldu"),
            ("Whitelist Enforced", "Beyaz Liste Uygulanır"),
            ("Folders", "Klasörler"),
            ("Files", "Dosyalar"),
            ("Clusters", "Kümeler"),
            ("Inspect & Trash", "İncele ve Çöp Sepetine Taşı"),
            ("Restore to Original Path", "Özgün Yola Geri Yükle"),
            ("Recent Operations", "Son İşlemler"),
            ("Appearance & Language", "Görünüm ve Dil"),
            ("Scan Defaults", "Tarama Varsayılanları"),
            ("Protected Whitelist", "Korumalı Beyaz Liste"),
            ("Updates & Transparency", "Güncellemeler ve Şeffaflık"),
        ] {
            m.insert(en, tr);
        }
        // Safety review: plan impacts, opt-ins, item reasons and operation results
        for (en, tr) in [
            ("more in History", "tanesi İşlem Geçmişi'nde"),
            ("Operation finished with problems.", "İşlem sorunlarla tamamlandı."),
            ("Nothing was changed.", "Hiçbir şey değiştirilmedi."),
            (
                "Wait for the scan to finish before reviewing.",
                "İncelemeden önce taramanın bitmesini bekleyin.",
            ),
            (
                "Only MacMaid release pages on github.com are opened.",
                "Yalnızca github.com üzerindeki MacMaid sürüm sayfaları açılır.",
            ),
            (
                "Verified copies (same name and content)",
                "Doğrulanmış kopyalar (aynı ad ve içerik)",
            ),
            ("Mixed", "Karışık"),
            ("permanent", "kalıcı"),
            ("Restore from Trash", "Çöp Kutusundan Geri Yükle"),
            (
                "I authorize moving my selected personal files to the Trash.",
                "Seçtiğim kişisel dosyaların Çöp Kutusuna taşınmasına izin veriyorum.",
            ),
            (
                "I understand the selected items are deleted permanently and cannot be restored.",
                "Seçilen öğelerin kalıcı olarak silineceğini ve geri getirilemeyeceğini anlıyorum.",
            ),
            (
                "I understand SIGKILL stops the process immediately and its unsaved work is lost.",
                "SIGKILL'in işlemi hemen durduracağını ve kaydedilmemiş çalışmanın kaybolacağını anlıyorum.",
            ),
            (
                "I understand thinning removes local Time Machine restore points.",
                "İnceltmenin yerel Time Machine geri yükleme noktalarını sileceğini anlıyorum.",
            ),
            (
                "Only the exact reviewed cleanup actions below will be requested.",
                "Yalnızca aşağıda incelenen temizlik işlemleri istenecek.",
            ),
            (
                "The listed Trash items are deleted permanently. Items moved to Trash later are not touched.",
                "Listelenen Çöp Kutusu öğeleri kalıcı olarak silinir. Çöp Kutusuna daha sonra taşınan öğelere dokunulmaz.",
            ),
            (
                "The app must be closed. User-data components require explicit opt-in.",
                "Uygulama kapalı olmalı. Kullanıcı verisi bileşenleri açık onay gerektirir.",
            ),
            (
                "Project source is never touched; only proven generated artifacts move to Trash.",
                "Proje kaynağına asla dokunulmaz; yalnızca üretildiği kanıtlanan çıktılar Çöp Kutusuna taşınır.",
            ),
            (
                "Manager-safe cache deletion; tool binaries and runtimes will not be deleted.",
                "Yöneticiye uygun önbellek silme; araç ikili dosyaları ve çalışma ortamları silinmez.",
            ),
            (
                "SIGKILL immediately halts process execution. Unsaved work may be lost.",
                "SIGKILL işlemi hemen durdurur. Kaydedilmemiş çalışma kaybolabilir.",
            ),
            (
                "SIGTERM requests graceful process shutdown. Applications may lose unsaved work.",
                "SIGTERM işlemden düzgünce kapanmasını ister. Uygulamalar kaydedilmemiş çalışmayı kaybedebilir.",
            ),
            (
                "Selected files will move to ~/.Trash. Trash remains recoverable until emptied.",
                "Seçilen dosyalar ~/.Trash klasörüne taşınır. Çöp Kutusu boşaltılana kadar geri alınabilir.",
            ),
            (
                "Selected copies move to ~/.Trash. Before each move MacMaid re-reads the file and a kept copy and stops if they are no longer identical. With iCloud Desktop & Documents, a trashed copy is also removed from iCloud.",
                "Seçilen kopyalar ~/.Trash klasörüne taşınır. Her taşımadan önce MacMaid dosyayı ve tutulan kopyayı yeniden okur; artık aynı değillerse durur. iCloud Masaüstü ve Belgeler açıksa Çöp Kutusuna taşınan kopya iCloud'dan da kaldırılır.",
            ),
            (
                "Selected downloads will move to ~/.Trash.",
                "Seçilen indirmeler ~/.Trash klasörüne taşınır.",
            ),
            (
                "The item moves back to its original location. An existing file there is never replaced.",
                "Öğe özgün konumuna geri taşınır. Orada var olan bir dosyanın üzerine asla yazılmaz.",
            ),
            (
                "Apple normally manages local snapshots automatically. Use this only for an immediate space need; local recovery snapshots may be removed, while backup-disk history is not selected.",
                "Apple yerel anlık görüntüleri normalde kendisi yönetir. Bunu yalnızca acil yer ihtiyacında kullanın; yerel kurtarma anlık görüntüleri silinebilir, yedek diskindeki geçmiş seçilmez.",
            ),
            (
                "Only disposable browser caches are removed. Cookies, sessions and site data stay untouched.",
                "Yalnızca atılabilir tarayıcı önbellekleri silinir. Çerezler, oturumlar ve site verileri olduğu gibi kalır.",
            ),
            ("User application cache", "Kullanıcı uygulama önbelleği"),
            ("Application and system log file", "Uygulama ve sistem günlük dosyası"),
            ("Crash logs and diagnostic dumps", "Çökme günlükleri ve tanılama dökümleri"),
            (
                "Window state and saved application data",
                "Pencere durumu ve kaydedilmiş uygulama verisi",
            ),
            (
                "Disposable browser cache; cookies, sessions and site data are excluded",
                "Atılabilir tarayıcı önbelleği; çerezler, oturumlar ve site verileri hariç",
            ),
            (
                "Disposable browser cache; site data is excluded",
                "Atılabilir tarayıcı önbelleği; site verileri hariç",
            ),
            (
                "Older installer image (reversible Trash move)",
                "Eski yükleyici kalıbı (geri alınabilir Çöp Kutusu taşıması)",
            ),
            (
                "Permanently deletes the items in Trash; each item is listed for review",
                "Çöp Kutusundaki öğeleri kalıcı olarak siler; her öğe inceleme için listelenir",
            ),
            ("Item in Trash; deleted permanently", "Çöp Kutusundaki öğe; kalıcı olarak silinir"),
            ("System temporary directory item", "Sistem geçici klasörü öğesi"),
            (
                "Removes stale lockfiles and outdated downloads through Homebrew",
                "Homebrew ile eski kilit dosyalarını ve eskimiş indirmeleri kaldırır",
            ),
            ("Reviewed application bundle", "İncelenen uygulama paketi"),
            ("Exact bundle-ID-derived component", "Paket kimliğinden türetilmiş bileşen"),
            ("User-selected disk analyzer item", "Disk haritasında seçilen öğe"),
            (
                "Redundant duplicate copy; a byte-identical copy is verified to remain",
                "Fazla kopya; bayt bayt aynı bir kopyanın kaldığı doğrulanır",
            ),
            (
                "User-selected large/old file candidate",
                "Seçilen büyük/eski dosya adayı",
            ),
            (
                "Categorized download item (installer, archive, stale partial download or verified copy)",
                "Sınıflandırılmış indirme (yükleyici, arşiv, eski yarım indirme veya doğrulanmış kopya)",
            ),
            (
                "Time Machine chooses reclaimable local APFS snapshots",
                "Time Machine geri kazanılabilir yerel APFS anlık görüntülerini seçer",
            ),
            (
                "Build artifacts, intermediate files, and module indexes",
                "Derleme çıktıları, ara dosyalar ve modül dizinleri",
            ),
            (
                "Symbols for previously connected iOS devices; needed to symbolicate their crash logs and re-copied when a device reconnects",
                "Daha önce bağlanan iOS aygıtlarının sembolleri; çökme günlüklerini çözmek için gerekir ve aygıt yeniden bağlanınca tekrar kopyalanır",
            ),
            ("iOS Simulator assets and runtime caches", "iOS Simulator varlıkları ve çalışma önbellekleri"),
            ("Downloaded .crate archive packages", "İndirilmiş .crate arşiv paketleri"),
            ("Cloned git dependencies for Cargo projects", "Cargo projeleri için klonlanmış git bağımlılıkları"),
            ("Global tarball download cache for npm", "npm için genel tarball indirme önbelleği"),
            ("Bun package install cache", "Bun paket kurulum önbelleği"),
            ("Python wheel and source download cache", "Python wheel ve kaynak indirme önbelleği"),
            (
                "Poetry package metadata cache; virtual environments are kept",
                "Poetry paket üstveri önbelleği; sanal ortamlar korunur",
            ),
            (
                "Downloaded Poetry wheels and sdists; virtual environments are kept",
                "İndirilmiş Poetry wheel ve sdist dosyaları; sanal ortamlar korunur",
            ),
            (
                "Downloaded dependencies and transform caches for Gradle",
                "Gradle için indirilmiş bağımlılıklar ve dönüşüm önbellekleri",
            ),
            ("Analysis", "Analiz"),
            ("Local system utility", "Yerel sistem aracı"),
            ("used", "kullanılan"),
            ("Scan again", "Yeniden tara"),
            (
                "Find reclaimable space. Review every change.",
                "Geri kazanılabilir alanı bulun. Her değişikliği inceleyin.",
            ),
            ("Reclaimable storage", "Geri kazanılabilir alan"),
            ("categories", "kategori"),
            ("Ready for review", "İncelemeye hazır"),
            ("Nothing deleted", "Hiçbir şey silinmedi"),
            ("Scan completed", "Tarama tamamlandı"),
            ("Scan results", "Tarama sonuçları"),
            ("Select all", "Tümünü seç"),
            ("Clear all", "Temizle"),
            ("review required", "inceleme gerekli"),
            ("Review selected", "Seçilenleri incele"),
            (
                "Personal files, cookies and sessions stay untouched.",
                "Kişisel dosyalar, çerezler ve oturumlar korunur.",
            ),
            ("Verified target", "Doğrulanmış hedef"),
            (
                "Disposable application and system caches",
                "Atılabilir uygulama ve sistem önbellekleri",
            ),
            (
                "Disposable cache only · site data protected",
                "Yalnızca atılabilir önbellek · site verisi korunur",
            ),
            (
                "Rebuildable application caches",
                "Yeniden oluşturulabilir uygulama önbellekleri",
            ),
            (
                "Old logs and diagnostic reports",
                "Eski günlükler ve tanılama raporları",
            ),
            (
                "Rebuildable developer data",
                "Yeniden oluşturulabilir geliştirici verisi",
            ),
            (
                "Downloaded packages and cached archives",
                "İndirilmiş paketler ve önbelleğe alınmış arşivler",
            ),
            (
                "Temporary files recreated on demand",
                "İhtiyaç anında yeniden oluşturulan geçici dosyalar",
            ),
            ("Permanent · reviewed separately", "Kalıcı · ayrıca incelenir"),
            (
                "Unused installation packages",
                "Kullanılmayan kurulum paketleri",
            ),
            ("Old installers", "Eski yükleyiciler"),
            ("Developer caches", "Geliştirici önbellekleri"),
            (
                "Review the proposed cleanup before authorizing changes.",
                "Değişiklikleri yetkilendirmeden önce önerilen temizliği inceleyin.",
            ),
            (
                "Open a folder to inspect what occupies it.",
                "Neyin yer kapladığını görmek için bir klasör açın.",
            ),
            ("item", "öğe"),
        ] {
            m.insert(en, tr);
        }

        m
    });

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turkish_catalog_never_falls_back_to_english() {
        for key in [
            "Smart Clean",
            "App Uninstaller",
            "Memory & CPU",
            "Move to Trash",
            "Authorize & Execute",
            "Cookies, sessions, history and site data are never selected.",
            "Kept copy",
            "Partial total",
            "Subtotal",
            "Measuring…",
            "Folder sizes include their subfolders. Each listing counts shared hard links once, so tiles are shares of this folder and are not a guarantee of reclaimable space.",
            "Partial",
            "Not measured",
            "Also in this folder",
            "Entries without a drawn rectangle are listed here.",
            "No file sizes to draw yet. Open a folder from the list below.",
            "Local Processing",
            "Scans and cleanup run locally on this Mac.",
            "Update checks and opening the release page need network access, and only run when you start them.",
            "Uninstall with Homebrew",
            "Managed by Homebrew. The reviewed uninstall is permanent and runs",
            "Installed by the package",
            "MacMaid could not verify how this application was installed, so removal is unavailable.",
            "The bundle and selected leftovers move to Trash and remain recoverable.",
            "Mac Cleaner",
            "Mac Storage",
            "Safety Review",
            "Reversible via Trash",
            "Permanent Action",
            "Token active",
            "Trash-First Recovery",
            "Cookies Preserved",
            "All Subtabs Selected",
            "Volume Space",
            "Source Code Untouched",
            "Protected macOS Services Locked",
            "Loading application components…",
            "Size-First SHA-256 Hashing",
            "Restore to Original Path",
            "Appearance & Language",
        ] {
            assert_ne!(translate(key, Language::Turkish), key);
        }
    }

    #[test]
    fn scan_progress_stages_and_units_are_localized() {
        for key in [
            "Scanning storage...",
            "Scanning User Caches",
            "Scanning Logs & Diagnostics",
            "Scanning Saved Application State",
            "Scanning Browser Caches",
            "Scanning Installer Files",
            "Scanning Developer Tools",
            "Scanning Trash",
            "Scanning Temporary Files",
            "Scan Complete",
            "Browsers",
            "Downloads and Desktop",
            "Xcode, Cargo, Node, etc.",
            "Finding project folders",
            "Measuring project artifacts",
            "Reading duplicate candidates...",
            "Hashing duplicate candidates...",
            "folders",
            "entries",
        ] {
            assert_ne!(
                translate(key, Language::Turkish),
                key,
                "every scan progress string needs a Turkish entry: {key}"
            );
        }
    }

    #[test]
    fn project_purge_scope_text_describes_artifact_contents_not_skipped_artifacts() {
        let (english, turkish) = TRANSLATIONS_TR
            .iter()
            .find(|(key, _)| key.starts_with("Your home folder is searched recursively"))
            .map(|(key, value)| (*key, *value))
            .expect("the Project Purge scope text must be catalogued");
        assert!(
            !english.contains("generated artifacts are skipped"),
            "generated artifacts are the results, not skipped paths"
        );
        assert!(
            english.contains("artifact contents are not searched"),
            "the scope text must say artifact contents are not searched for nested projects"
        );
        assert!(
            english.contains("macOS controls folder access") && !english.contains("Full Disk"),
            "folder permissions stay under macOS control; the text must not promise access"
        );
        assert!(
            !turkish.contains("üretilmiş çıktılar atlanır") && turkish.contains("macOS"),
            "the Turkish entry must describe the same scope without claiming artifacts are skipped"
        );
    }

    #[test]
    fn local_processing_notice_names_the_network_features_without_a_zero_network_claim() {
        let local = translate(
            "Scans and cleanup run locally on this Mac.",
            Language::English,
        );
        let network = translate(
            "Update checks and opening the release page need network access, and only run when you start them.",
            Language::English,
        );
        assert!(!local.to_lowercase().contains("no network"));
        assert!(
            network.contains("Update checks") && network.contains("release page"),
            "the notice must name the features that need network access"
        );
        assert!(
            network.contains("only run when you start them"),
            "network access must stay user initiated"
        );
    }

    #[test]
    fn container_runtime_labels_and_states_are_catalogued() {
        use crate::container_runtimes::{DockerResourceKind, RuntimeKind};
        for kind in [
            RuntimeKind::DockerDesktop,
            RuntimeKind::OrbStack,
            RuntimeKind::Colima,
            RuntimeKind::Lima,
        ] {
            assert!(
                TRANSLATIONS_TR.contains_key(kind.display_name()),
                "runtime product names must be catalogued: {}",
                kind.display_name()
            );
        }
        let mut keys: Vec<&str> = [
            DockerResourceKind::Images,
            DockerResourceKind::Containers,
            DockerResourceKind::LocalVolumes,
            DockerResourceKind::BuildCache,
        ]
        .iter()
        .map(|kind| kind.label())
        .collect();
        keys.extend([
            "Container Runtimes",
            "Runtime data is managed by its own tool and is never cleaned here.",
            "Running",
            "Stopped",
            "reclaimable",
            "Docker engine is not running; showing disk usage only.",
            "Docker CLI not found; showing disk usage only.",
            "Docker did not return readable usage; showing disk usage only.",
            "Unattached disks",
            "Some runtime files could not be read; the size shown is a lower bound.",
        ]);
        for key in keys {
            assert_ne!(
                translate(key, Language::Turkish),
                key,
                "every container runtime string needs a Turkish entry: {key}"
            );
        }
    }
}
