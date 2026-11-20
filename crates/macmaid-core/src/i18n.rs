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
            ("Local Processing", "Yerel İşleme"),
            ("Scans and cleanup run locally on this Mac.", "Taramalar ve temizlik bu Mac'te yerel olarak çalışır."),
            ("Update checks and opening the release page need network access, and only run when you start them.", "Güncelleme denetimleri ve sürüm sayfasını açma ağ erişimi gerektirir; yalnızca siz başlattığınızda çalışır."),
            ("No changes were made.", "Hiçbir değişiklik yapılmadı."),
            ("Operation completed.", "İşlem tamamlandı."),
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
            ("Automated uninstall is unavailable because MacMaid cannot prove which package manager owns this application. Remove it with the tool that installed it.", "MacMaid bu uygulamanın hangi paket yöneticisine ait olduğunu kanıtlayamadığı için otomatik kaldırma kullanılamıyor. Uygulamayı kuran araçla kaldırın."),
            ("Homebrew cask name match, not ownership proof", "Homebrew cask adı eşleşmesi, sahiplik kanıtı değil"),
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
            ("Cache", "Önbellek"),
            ("Logs", "Günlükler"),
            ("Saved State", "Kaydedilmiş Durum"),
            ("Preferences", "Tercihler"),
            ("Application Support", "Uygulama Desteği"),
            ("Container", "Konteyner"),
            ("HTTP Storage", "HTTP Depolaması"),
            ("Operation", "İşlem"),
            ("Error", "Hata"),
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
            "Automated uninstall is unavailable because MacMaid cannot prove which package manager owns this application. Remove it with the tool that installed it.",
            "Homebrew cask name match, not ownership proof",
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
}
