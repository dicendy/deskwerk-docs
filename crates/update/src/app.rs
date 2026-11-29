//! Which app an installer or an update works on.

/// A Craft App, as its releases and installers know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct App {
    /// Machine name: repo, binary, package and asset stem (`photocraft`).
    pub id: &'static str,
    /// Display name (`PhotoCraft`).
    pub name: &'static str,
    /// What it's for, in a few words (English). Written into the menu entries installers add.
    pub tagline: &'static str,
    /// GitHub `owner/repo`. Releases are only ever downloaded from this repository.
    pub repo: &'static str,
    /// Older names its release assets may carry (PdfCraft shipped as PrintCraft until 0.2.1).
    pub former_ids: &'static [&'static str],
    /// Older display names its installers registered (PdfCraft's MSI said PrintCraft until 0.2.1).
    pub former_names: &'static [&'static str],
    /// Its 128 px PNG icon, for the menu entry written beside an AppImage. `None`: no icon.
    pub icon_png: Option<&'static [u8]>,
    /// Its accent colour (sRGB), for the update prompt's buttons and highlights: the app's brand
    /// colour, as ArtCraft Launcher shows it. `None`: the default blue.
    pub accent: Option<[u8; 3]>,
    /// Who makes it, shown as "by <developer>" in the update prompt. [`DEVELOPER`] unless the app
    /// says otherwise.
    pub developer: &'static str,
    /// Reverse-DNS id: macOS `CFBundleIdentifier`, Flatpak id and Linux desktop-file id. `None`:
    /// the suite's `ai.storyteller.<id>`. See [`App::bundle_id`].
    pub reverse_dns: Option<&'static str>,
    /// The `Manufacturer` of the app's Windows Installer package, which Windows lists as the
    /// uninstall entry's `Publisher`. [`MSI_PUBLISHER`] unless the app says otherwise.
    pub msi_publisher: &'static str,
    /// The `HKMU` key (under `HKLM` for an install for everyone) where the MSI writes `InstallDir`.
    /// `None`: `SOFTWARE\<name>`. See [`App::install_dir_key`].
    pub install_dir_key: Option<&'static str>,
    /// The MSI's default folder under Program Files (`Deskwerk\Docs`), backslash-separated.
    /// `None`: `<name>`, the suite's older default.
    pub program_files_dir: Option<&'static str>,
    /// The `Info.plist` key carrying the full version, pre-release suffix included. `None`:
    /// `<name>Version`. See [`App::plist_version_key`].
    pub plist_version_key: Option<&'static str>,
    /// The Apple Developer team whose Developer ID signature a macOS update must carry. `None`:
    /// the app's releases are not Developer ID signed, so a macOS copy never replaces itself and
    /// the update prompt offers the download instead.
    pub apple_team: Option<&'static str>,
}

/// The developer of every app in the storytold organisation.
pub const DEVELOPER: &str = "ArtCraft";

/// Who the suite's Windows Installer packages name as their publisher.
pub const MSI_PUBLISHER: &str = "Learning Machines LLC";

/// The Apple Developer team that signs every suite app.
pub const APPLE_TEAM: &str = "DJ6XS33FX8";

impl App {
    /// An app with no former names and no icon.
    pub const fn new(id: &'static str, name: &'static str, tagline: &'static str, repo: &'static str) -> Self {
        Self {
            id,
            name,
            tagline,
            repo,
            former_ids: &[],
            former_names: &[],
            icon_png: None,
            accent: None,
            developer: DEVELOPER,
            reverse_dns: None,
            msi_publisher: MSI_PUBLISHER,
            install_dir_key: None,
            program_files_dir: None,
            plist_version_key: None,
            apple_team: Some(APPLE_TEAM),
        }
    }

    /// The macOS bundle id, Flatpak id and Linux desktop-file id: [`App::reverse_dns`], else
    /// `ai.storyteller.<id>`.
    pub fn bundle_id(&self) -> String {
        self.reverse_dns.map_or_else(|| format!("ai.storyteller.{}", self.id), str::to_string)
    }

    /// The registry key (under `HKLM`) where the app's MSI records `InstallDir`.
    pub fn install_dir_key(&self) -> String {
        self.install_dir_key.map_or_else(|| format!(r"SOFTWARE\{}", self.name), str::to_string)
    }

    /// The app's default folder under a Program Files root.
    pub fn program_files_folder(&self, root: &std::path::Path) -> std::path::PathBuf {
        match self.program_files_dir {
            Some(dir) => dir.split('\\').filter(|part| !part.is_empty()).fold(root.to_path_buf(), |path, part| path.join(part)),
            None => root.join(self.name),
        }
    }

    /// The `Info.plist` key with the app's full version.
    pub fn plist_version_key(&self) -> String {
        self.plist_version_key.map_or_else(|| format!("{}Version", self.name), str::to_string)
    }

    pub fn releases_url(&self) -> String {
        format!("https://github.com/{}/releases", self.repo)
    }

    pub fn repo_url(&self) -> String {
        format!("https://github.com/{}", self.repo)
    }

    /// The app's page on getartcraft.com.
    pub fn website(&self) -> String {
        format!("https://getartcraft.com/apps/{}", self.id)
    }

    /// Asset stems this app's releases may use, current first.
    pub fn stems(&self) -> impl Iterator<Item = &'static str> + '_ {
        std::iter::once(self.id).chain(self.former_ids.iter().copied())
    }

    /// Display names this app's installers may have registered, current first.
    pub fn names(&self) -> impl Iterator<Item = &'static str> + '_ {
        std::iter::once(self.name).chain(self.former_names.iter().copied())
    }

    /// Looks up an app in the Craft App Suite catalog by its id.
    pub fn by_id(id: &str) -> Option<&'static App> {
        crate::suite::by_id(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn former_names_follow_the_current_one() {
        let pdf =
            App { former_ids: &["printcraft"], former_names: &["PrintCraft"], ..App::new("pdfcraft", "PdfCraft", "PDFs", "storytold/pdfcraft") };
        assert_eq!(pdf.stems().collect::<Vec<_>>(), ["pdfcraft", "printcraft"]);
        assert_eq!(pdf.names().collect::<Vec<_>>(), ["PdfCraft", "PrintCraft"]);
        assert_eq!(pdf.bundle_id(), "ai.storyteller.pdfcraft");
        assert_eq!(pdf.releases_url(), "https://github.com/storytold/pdfcraft/releases");
        assert_eq!(pdf.install_dir_key(), r"SOFTWARE\PdfCraft");
        assert_eq!(pdf.plist_version_key(), "PdfCraftVersion");
        assert_eq!(pdf.program_files_folder(std::path::Path::new("C:/PF")), std::path::Path::new("C:/PF").join("PdfCraft"));
        assert_eq!((pdf.msi_publisher, pdf.apple_team), (MSI_PUBLISHER, Some(APPLE_TEAM)));
    }

    #[test]
    fn an_app_can_name_its_own_installer_identity() {
        let app = App {
            reverse_dns: Some("eu.example.Writer"),
            msi_publisher: "Example",
            install_dir_key: Some(r"Software\Example\Writer"),
            program_files_dir: Some(r"Example\Writer"),
            plist_version_key: Some("ExampleWriterVersion"),
            apple_team: None,
            ..App::new("example-writer", "Example Writer", "Writing", "example/writer")
        };
        assert_eq!(app.bundle_id(), "eu.example.Writer");
        assert_eq!(app.install_dir_key(), r"Software\Example\Writer");
        assert_eq!(app.plist_version_key(), "ExampleWriterVersion");
        let root = std::path::Path::new("C:/PF");
        assert_eq!(app.program_files_folder(root), root.join("Example").join("Writer"));
    }
}
