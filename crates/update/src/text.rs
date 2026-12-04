//! The dialogs' texts in the apps' interface languages (en, ru, de, fr). `{app}`, `{version}`
//! and the like are filled in by the UI.

pub struct Texts {
    pub title: &'static str,
    pub checking: &'static str,
    pub up_to_date: &'static str,
    pub available: &'static str,
    pub you_have: &'static str,
    pub whats_new: &'static str,
    pub mandatory: &'static str,
    pub download_install: &'static str,
    pub later: &'static str,
    pub close: &'static str,
    pub retry: &'static str,
    pub cancel: &'static str,
    pub hide: &'static str,
    pub downloading: &'static str,
    pub verifying: &'static str,
    pub ready: &'static str,
    pub install_now: &'static str,
    pub busy_work: &'static str,
    pub auto_install: &'static str,
    pub installing: &'static str,
    pub incompatible: &'static str,
    pub network: &'static str,
    pub rejected: &'static str,
    pub download_failed: &'static str,
    pub package_failed: &'static str,
    pub handoff_failed: &'static str,
    pub healthy: &'static str,
    pub reboot: &'static str,
    pub cancelled: &'static str,
    pub busy_installer: &'static str,
    pub refused: &'static str,
    pub install_failed: &'static str,
    pub launch_failed: &'static str,
    pub log: &'static str,
    pub not_configured: &'static str,
    pub unsupported: &'static str,
    pub not_installed: &'static str,
    pub details: &'static str,
}

impl Texts {
    /// Every text, as templates with their `{placeholders}` (the apps' interface audits).
    pub fn all(&self) -> [&'static str; 38] {
        [
            self.title,
            self.checking,
            self.up_to_date,
            self.available,
            self.you_have,
            self.whats_new,
            self.mandatory,
            self.download_install,
            self.later,
            self.close,
            self.retry,
            self.cancel,
            self.hide,
            self.downloading,
            self.verifying,
            self.ready,
            self.install_now,
            self.busy_work,
            self.auto_install,
            self.installing,
            self.incompatible,
            self.network,
            self.rejected,
            self.download_failed,
            self.package_failed,
            self.handoff_failed,
            self.healthy,
            self.reboot,
            self.cancelled,
            self.busy_installer,
            self.refused,
            self.install_failed,
            self.launch_failed,
            self.log,
            self.not_configured,
            self.unsupported,
            self.not_installed,
            self.details,
        ]
    }
}

const EN: Texts = Texts {
    title: "Updates",
    checking: "Checking for updates…",
    up_to_date: "{app} {version} is the latest version.",
    available: "{app} {version} is available.",
    you_have: "You have version {version}.",
    whats_new: "What's new",
    mandatory: "This update is required: {reason}",
    download_install: "Download and install",
    later: "Later",
    close: "Close",
    retry: "Try again",
    cancel: "Cancel",
    hide: "Hide",
    downloading: "Downloading {app} {version}…",
    verifying: "Checking the downloaded update…",
    ready: "{app} {version} is ready to install. {app} will close and open again when it is done.",
    install_now: "Install now",
    busy_work: "Save or close documents with unsaved changes first.",
    auto_install: "Installing the required update in {seconds} s…",
    installing: "Starting the installation…",
    incompatible: "{app} {version} needs Windows build {min} or later. This computer has build {build}.",
    network: "Could not reach the update server. Check the connection and try again.",
    rejected: "The update server's answer did not pass the security checks, so nothing was installed.",
    download_failed: "The update could not be downloaded.",
    package_failed: "The downloaded update did not pass the security checks and was deleted.",
    handoff_failed: "The installation could not be started.",
    healthy: "{app} was updated to version {version}.",
    reboot: "{app} {version} is installed. Restart Windows to finish the update.",
    cancelled: "The update to {version} was cancelled. You can install it later from Help › Check for Updates.",
    busy_installer: "Another installation was running. Try the update again when it finishes.",
    refused: "The update to {version} was not installed: the package did not pass the checks before installation.",
    install_failed: "The update to {version} failed. {app} was not changed.",
    launch_failed: "{app} {version} was installed but did not start correctly.",
    log: "Log",
    not_configured: "This build of {app} does not check for updates.",
    unsupported: "Automatic updates are available for the Windows version of {app} only.",
    not_installed: "Automatic updates work for {app} installed with its Windows installer only.",
    details: "Details",
};

const RU: Texts = Texts {
    title: "Обновления",
    checking: "Проверка обновлений…",
    up_to_date: "Установлена последняя версия {app} {version}.",
    available: "Доступна новая версия {app} {version}.",
    you_have: "Сейчас установлена версия {version}.",
    whats_new: "Что нового",
    mandatory: "Это обязательное обновление: {reason}",
    download_install: "Скачать и установить",
    later: "Позже",
    close: "Закрыть",
    retry: "Повторить",
    cancel: "Отмена",
    hide: "Скрыть",
    downloading: "Загрузка {app} {version}…",
    verifying: "Проверка загруженного обновления…",
    ready: "{app} {version} готов к установке. {app} закроется и откроется снова после установки.",
    install_now: "Установить сейчас",
    busy_work: "Сначала сохраните или закройте документы с несохраненными изменениями.",
    auto_install: "Обязательное обновление будет установлено через {seconds} с…",
    installing: "Запуск установки…",
    incompatible: "Для {app} {version} нужна Windows сборки {min} или новее. На этом компьютере сборка {build}.",
    network: "Не удалось связаться с сервером обновлений. Проверьте подключение и повторите.",
    rejected: "Ответ сервера обновлений не прошел проверку безопасности, ничего не установлено.",
    download_failed: "Не удалось скачать обновление.",
    package_failed: "Загруженное обновление не прошло проверку безопасности и удалено.",
    handoff_failed: "Не удалось запустить установку.",
    healthy: "{app} обновлен до версии {version}.",
    reboot: "{app} {version} установлен. Перезагрузите Windows, чтобы завершить обновление.",
    cancelled: "Обновление до {version} отменено. Установить его можно позже: Справка › Проверить обновления.",
    busy_installer: "Шла другая установка. Повторите обновление, когда она закончится.",
    refused: "Обновление до {version} не установлено: пакет не прошел проверку перед установкой.",
    install_failed: "Не удалось установить обновление до {version}. {app} не изменен.",
    launch_failed: "{app} {version} установлен, но не запустился как положено.",
    log: "Журнал",
    not_configured: "Эта сборка {app} не проверяет обновления.",
    unsupported: "Автообновление есть только у версии {app} для Windows.",
    not_installed: "Автообновление работает только для {app}, установленного через его установщик Windows.",
    details: "Подробности",
};

const DE: Texts = Texts {
    title: "Updates",
    checking: "Suche nach Updates…",
    up_to_date: "{app} {version} ist die neueste Version.",
    available: "{app} {version} ist verfügbar.",
    you_have: "Installiert ist Version {version}.",
    whats_new: "Neuerungen",
    mandatory: "Dieses Update ist erforderlich: {reason}",
    download_install: "Herunterladen und installieren",
    later: "Später",
    close: "Schließen",
    retry: "Erneut versuchen",
    cancel: "Abbrechen",
    hide: "Ausblenden",
    downloading: "{app} {version} wird heruntergeladen…",
    verifying: "Das heruntergeladene Update wird geprüft…",
    ready: "{app} {version} ist bereit zur Installation. {app} wird geschlossen und danach wieder geöffnet.",
    install_now: "Jetzt installieren",
    busy_work: "Speichern oder schließen Sie zuerst Dokumente mit ungespeicherten Änderungen.",
    auto_install: "Das erforderliche Update wird in {seconds} s installiert…",
    installing: "Installation wird gestartet…",
    incompatible: "{app} {version} benötigt Windows-Build {min} oder neuer. Dieser Computer hat Build {build}.",
    network: "Der Update-Server ist nicht erreichbar. Prüfen Sie die Verbindung und versuchen Sie es erneut.",
    rejected: "Die Antwort des Update-Servers hat die Sicherheitsprüfung nicht bestanden. Es wurde nichts installiert.",
    download_failed: "Das Update konnte nicht heruntergeladen werden.",
    package_failed: "Das heruntergeladene Update hat die Sicherheitsprüfung nicht bestanden und wurde gelöscht.",
    handoff_failed: "Die Installation konnte nicht gestartet werden.",
    healthy: "{app} wurde auf Version {version} aktualisiert.",
    reboot: "{app} {version} ist installiert. Starten Sie Windows neu, um das Update abzuschließen.",
    cancelled: "Das Update auf {version} wurde abgebrochen. Sie können es später über Hilfe › Nach Updates suchen installieren.",
    busy_installer: "Eine andere Installation lief gerade. Versuchen Sie das Update erneut, wenn sie beendet ist.",
    refused: "Das Update auf {version} wurde nicht installiert: Das Paket hat die Prüfung vor der Installation nicht bestanden.",
    install_failed: "Das Update auf {version} ist fehlgeschlagen. {app} wurde nicht verändert.",
    launch_failed: "{app} {version} wurde installiert, ist aber nicht richtig gestartet.",
    log: "Protokoll",
    not_configured: "Dieser Build von {app} sucht nicht nach Updates.",
    unsupported: "Automatische Updates gibt es nur für die Windows-Version von {app}.",
    not_installed: "Automatische Updates funktionieren nur für {app}, das mit dem Windows-Installer installiert wurde.",
    details: "Details",
};

const FR: Texts = Texts {
    title: "Mises à jour",
    checking: "Recherche de mises à jour…",
    up_to_date: "{app} {version} est la dernière version.",
    available: "{app} {version} est disponible.",
    you_have: "La version installée est {version}.",
    whats_new: "Nouveautés",
    mandatory: "Cette mise à jour est obligatoire : {reason}",
    download_install: "Télécharger et installer",
    later: "Plus tard",
    close: "Fermer",
    retry: "Réessayer",
    cancel: "Annuler",
    hide: "Masquer",
    downloading: "Téléchargement de {app} {version}…",
    verifying: "Vérification de la mise à jour téléchargée…",
    ready: "{app} {version} est prêt à être installé. {app} se fermera puis se rouvrira à la fin.",
    install_now: "Installer maintenant",
    busy_work: "Enregistrez ou fermez d'abord les documents qui ont des modifications non enregistrées.",
    auto_install: "Installation de la mise à jour obligatoire dans {seconds} s…",
    installing: "Démarrage de l'installation…",
    incompatible: "{app} {version} nécessite la build Windows {min} ou ultérieure. Cet ordinateur a la build {build}.",
    network: "Impossible de joindre le serveur de mises à jour. Vérifiez la connexion et réessayez.",
    rejected: "La réponse du serveur de mises à jour n'a pas passé les contrôles de sécurité. Rien n'a été installé.",
    download_failed: "La mise à jour n'a pas pu être téléchargée.",
    package_failed: "La mise à jour téléchargée n'a pas passé les contrôles de sécurité et a été supprimée.",
    handoff_failed: "L'installation n'a pas pu démarrer.",
    healthy: "{app} a été mis à jour vers la version {version}.",
    reboot: "{app} {version} est installé. Redémarrez Windows pour terminer la mise à jour.",
    cancelled: "La mise à jour vers {version} a été annulée. Vous pourrez l'installer plus tard depuis Aide › Rechercher des mises à jour.",
    busy_installer: "Une autre installation était en cours. Réessayez la mise à jour quand elle sera terminée.",
    refused: "La mise à jour vers {version} n'a pas été installée : le paquet n'a pas passé les contrôles avant l'installation.",
    install_failed: "La mise à jour vers {version} a échoué. {app} n'a pas été modifié.",
    launch_failed: "{app} {version} a été installé mais n'a pas démarré correctement.",
    log: "Journal",
    not_configured: "Cette version de {app} ne recherche pas de mises à jour.",
    unsupported: "Les mises à jour automatiques existent uniquement pour la version Windows de {app}.",
    not_installed: "Les mises à jour automatiques fonctionnent uniquement pour {app} installé avec son programme d'installation Windows.",
    details: "Détails",
};

/// The texts for an interface language code (`ru`, `de-DE`, …); English otherwise.
pub fn texts(lang: &str) -> &'static Texts {
    match lang.split(['-', '_']).next().unwrap_or("").to_ascii_lowercase().as_str() {
        "ru" => &RU,
        "de" => &DE,
        "fr" => &FR,
        _ => &EN,
    }
}

/// Fills `{name}` placeholders.
pub fn fill(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_language_keeps_the_placeholders() {
        for lang in ["en", "ru", "de", "fr"] {
            let t = super::texts(lang);
            for s in [t.up_to_date, t.available, t.downloading, t.ready, t.healthy, t.reboot] {
                assert!(s.contains("{version}"), "{lang}: {s}");
            }
            assert!(t.incompatible.contains("{min}") && t.incompatible.contains("{build}"), "{lang}");
            assert!(t.mandatory.contains("{reason}") && t.auto_install.contains("{seconds}"), "{lang}");
        }
        assert_eq!(super::fill("{app} {version}", &[("app", "A"), ("version", "1.0.0")]), "A 1.0.0");
        assert!(std::ptr::eq(super::texts("de-AT"), super::texts("de")));
    }
}
