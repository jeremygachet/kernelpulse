[English](BUILD.md) · Français

# Guide de compilation locale

KernelPulse n'a **pas de CI** : rien ne s'exécute sur GitHub Actions. Chaque compilation, test et
contrôle qualité se lance sur votre propre machine, sous Linux et sous Windows.

## Ubuntu

### Paquets système

```bash
sudo apt update
sudo apt install build-essential pkg-config libxkbcommon-dev libgtk-3-dev libdbus-1-dev \
                 mesa-vulkan-drivers xvfb mingw-w64
```

| Paquet | Rôle |
|---|---|
| `build-essential pkg-config` | Chaîne C et découverte des bibliothèques |
| `libxkbcommon-dev libgtk-3-dev` | Dépendances de fenêtrage de l'interface |
| `libdbus-1-dev` | Accès au trousseau |
| `mesa-vulkan-drivers` | Fournit **lavapipe**, un moteur Vulkan logiciel : requis par les tests de captures egui_kittest sur une machine sans GPU |
| `xvfb` | Écran virtuel : benchs et tests d'interface sans écran |
| `mingw-w64` | Compilateur croisé Windows : `cargo xtask check` vérifie aussi la compilation Windows, et SQLite embarqué est compilé en C |

### Outils Rust

```bash
rustup target add x86_64-pc-windows-gnu
cargo install cargo-deny cargo-audit cargo-llvm-cov
```

La version de Rust est épinglée par `rust-toolchain.toml` et installée automatiquement par rustup.

## Windows

Installez **Visual Studio Build Tools** avec la charge de travail « Développement Desktop en C++ »,
puis [rustup](https://rustup.rs). La version de Rust reste épinglée par `rust-toolchain.toml`.

Sous **Windows ARM64** (PC Snapdragon), la bibliothèque de cryptographie (`aws-lc-sys`) a aussi besoin de
`clang` : ajoutez le composant « Compilateur C++ Clang pour Windows » aux Build Tools, ou installez
[LLVM](https://llvm.org), puis compilez depuis un PowerShell où `clang-cl` est trouvé :

```powershell
$env:PATH = "C:\Program Files\LLVM\bin;$env:PATH"
$env:CC_aarch64_pc_windows_msvc = 'clang-cl'
$env:CXX_aarch64_pc_windows_msvc = 'clang-cl'
cargo build --release -p kernelpulse -p kernelpulse-collector
```

## Commandes

Lancez tout depuis la racine du dépôt.

```bash
# Barrière qualité : docs, fmt, clippy, vérification Windows, tests, deny, audit, couverture
cargo xtask check
cargo xtask check --fast      # mêmes contrôles sans l'étape de couverture, pour la boucle de développement
cargo xtask check --offline   # sans accès réseau : saute entièrement `cargo audit` et le contrôle des avis
                              # de `cargo deny` (licences, interdits et sources restent vérifiés)

# Binaires de production de l'interface et du collecteur
cargo build --release -p kernelpulse -p kernelpulse-collector

# Benchmark des ressources : une cible à la fois, échantillonnée pendant --secs secondes (60 par défaut).
# Il compile le binaire release, écrit target/bench/<cible>-<date>.json et sort en erreur si un budget
# est dépassé (--no-gate se contente de rapporter). --binary <chemin> mesure un autre binaire.
# Le benchmark utilise un dossier de configuration jetable (la visite guidée y est marquée comme
# terminée) : vos vrais réglages ne sont jamais lus ni modifiés. Le collecteur demande --secs 1800
# (au moins trois écritures sur disque au préréglage par défaut, une toutes les 5 minutes), sinon
# le débit d'écriture par jour est extrapolé à partir de trop peu d'écritures.
cargo xtask bench --target collector --secs 1800
cargo xtask bench --target gui --secs 600
```

Sous Linux sans écran, préfixez les tests d'interface et les benchs par `xvfb-run` :

```bash
xvfb-run -a cargo xtask bench --target gui --secs 600
```

## Installer et désinstaller

Il n'y a pas encore de paquet (MSI, `.deb`). Des scripts installent les deux programmes de production pour
l'utilisateur courant, sans droits administrateur, et les retirent proprement. Compilez d'abord
(`cargo build --release ...` ci-dessus).

```powershell
# Windows (Windows PowerShell 5.1 ou plus récent), depuis la racine du dépôt
powershell -ExecutionPolicy Bypass -File scripts\windows\install.ps1              # -Autostart en plus : lancer le collecteur avec la session
powershell -ExecutionPolicy Bypass -File scripts\windows\uninstall.ps1            # pose la question des données
powershell -ExecutionPolicy Bypass -File scripts\windows\uninstall.ps1 -PurgeData # supprime aussi les données, sans question
```

```bash
# Linux, depuis la racine du dépôt
sh scripts/linux/install.sh                  # --autostart en plus : lancer le collecteur avec la session
sh scripts/linux/uninstall.sh                # pose la question des données
sh scripts/linux/uninstall.sh --purge-data   # supprime aussi les données, sans question
```

| | Windows | Linux |
|---|---|---|
| Programmes | `%LOCALAPPDATA%\Programs\KernelPulse` | `~/.local/bin` |
| Menu | raccourci « KernelPulse » du menu Démarrer | `~/.local/share/applications/kernelpulse.desktop` |
| Désinstaller depuis | Paramètres > Applications > Applications installées, ou le script | `sh ~/.local/lib/kernelpulse/uninstall.sh` |

- **L'installation** copie les programmes et vérifie chaque copie (SHA-256 sous Windows, octet par octet sous
  Linux). Réinstallez pour mettre à jour : les programmes lancés depuis ce dossier sont arrêtés, et le
  collecteur est relancé s'il tournait.
- **Une installation est complète ou ne change rien.** Les nouveaux fichiers sont copiés et vérifiés à côté des
  anciens avant tout arrêt. Si une étape suivante échoue, la version précédente est remise en place, son
  collecteur est relancé, et les dernières lignes disent quelle version est en place. Après une coupure de
  courant, réinstallez.
- **Une mise à jour n'active ni ne désactive jamais le démarrage automatique** (sauf avec `-Autostart` ou
  `--autostart`) : elle enregistre seulement la nouvelle empreinte (`kernelpulse-collector --refresh-autostart`).
  Désactivé dans le Gestionnaire des tâches, il le reste.
- Sous Windows, un KernelPulse lancé en administrateur ne peut pas être vérifié : les scripts s'arrêtent avant
  tout changement et vous demandent de le fermer.
- **La désinstallation** n'arrête que les programmes lancés depuis ce dossier, retire le démarrage automatique,
  puis les fichiers copiés par l'installation, le raccourci et l'entrée Windows. Tout autre fichier est laissé.
- **L'historique, les réglages et les clés d'API sont conservés par défaut.** Leur suppression est définitive.
- Si le collecteur signale un échec, les programmes restent en place pour que vous puissiez recommencer.
- Un chemin qui passe par une jonction ou un lien symbolique est refusé, de même que, sous Windows, un dossier qui ne
  s'appelle pas `KernelPulse`.

### À la main

L'ordre compte : une fois les programmes supprimés, plus rien ne peut retirer le démarrage automatique pour vous.

1. Fermez la fenêtre de KernelPulse et arrêtez le collecteur (Gestionnaire des tâches sous Windows,
   `pkill -x kernelpulse-col` sous Linux, qui raccourcit le nom à 15 caractères).
2. Lancez `kernelpulse-collector --uninstall`. Ajoutez `--purge-data` pour supprimer aussi l'historique, les
   réglages et les clés d'API. Il affiche une ligne par étape (`removed`, `kept`, `nothing to remove` ou `FAILED`)
   et sort avec le code 1 si une étape a échoué. Sous Windows, ajoutez `2>&1 | more` pour voir la sortie.
3. Supprimez les fichiers des programmes et le raccourci.

`--purge-data` a besoin du programme `kernelpulse` à côté du collecteur : c'est lui qui a accès au trousseau
(`kernelpulse --delete-api-keys`). La suppression est refusée tant qu'un collecteur tourne, et pour des dossiers
déplacés par `KERNELPULSE_DATA_DIR` ou `KERNELPULSE_CONFIG_DIR`.

Quand le démarrage automatique appartient à une autre copie de KernelPulse qui existe encore, `--uninstall` le
conserve, et `--purge-data` est refusé : cette copie utilise les mêmes données.

## Démarrage automatique

Le collecteur peut démarrer avec la session. L'installation est sûre par conception : elle refuse
de s'installer depuis un dossier temporaire ou de téléchargements (et, sous Linux, depuis un dossier
inscriptible par tous), et enregistre le SHA-256 de l'exécutable pour qu'un changement ultérieur
soit signalé. Sous Windows, le contrôle des droits d'accès du dossier n'est pas encore fait :
installez le collecteur depuis un dossier que seuls vous et les administrateurs peuvent modifier.

- **Linux** : une entrée de bureau `~/.config/autostart/kernelpulse-collector.desktop` (`Exec=` entre guillemets).
- **Windows** : une valeur `kernelpulse-collector` dans la clé `Run` de l'utilisateur (chemin entre guillemets).
- Dans les deux cas : le chemin et le SHA-256 du binaire enregistré sont consignés dans le dossier de configuration.

### Commandes

Chaque option fait une seule action puis quitte. Elle enregistre **l'exécutable que vous lancez** :
lancez-la donc depuis son emplacement définitif (jamais depuis un dossier temporaire ou de téléchargements).

```bash
# Linux
./kernelpulse-collector --install-autostart     # affiche "autostart installed"
./kernelpulse-collector --autostart-status      # "autostart: installed (Ok)" ou "autostart: not installed (NotInstalled)"
./kernelpulse-collector --uninstall-autostart   # supprime l'entrée et l'enregistrement : "autostart removed"
```

```powershell
# Windows (PowerShell)
.\kernelpulse-collector.exe --install-autostart   2>&1 | more
.\kernelpulse-collector.exe --autostart-status    2>&1 | more
.\kernelpulse-collector.exe --uninstall-autostart 2>&1 | more
Get-ItemProperty HKCU:\Software\Microsoft\Windows\CurrentVersion\Run | Select-Object kernelpulse-collector
```

Le collecteur Windows est compilé sans console : ses messages ne vous parviennent que si la sortie est
redirigée ou passée dans un tube (d'où `2>&1 | more`). La dernière commande affiche la valeur `Run`
enregistrée. Réinstaller écrase l'entrée et enregistre à nouveau l'empreinte.

Une installation refusée quitte avec le code 1 et affiche `error: unsafe location for autostart: ...` ;
rien n'est écrit. Déplacez l'exécutable vers un dossier normal (par exemple `~/.local/bin` ou
`C:\Program Files\KernelPulse`) et relancez `--install-autostart`.

### Récupération

À chaque démarrage, une seule fois, le collecteur recalcule le SHA-256 du binaire enregistré et le compare
à l'enregistrement. Un problème n'est jamais corrigé en silence : il apparaît comme avertissement dans
l'interface (onglet Diagnostic) et comme notification.

- **Programme modifié** (`autostart_hash_changed`, « Le programme de démarrage automatique a changé
  depuis l'installation ») : le binaire diffère de celui que vous aviez enregistré, par exemple après une mise à
  jour, ou après un remplacement que vous n'avez pas fait. Si le changement est le vôtre, relancez
  `--install-autostart` depuis le nouveau binaire pour enregistrer son empreinte. Sinon, considérez la
  machine comme suspecte : lancez `--uninstall-autostart`, restaurez un binaire de confiance, puis réinstallez.
- **Programme absent** (`autostart_exe_missing`, « Le programme de démarrage automatique est introuvable ») : le
  fichier enregistré a été déplacé ou supprimé. Lancez `--uninstall-autostart`, puis `--install-autostart`
  depuis le nouvel emplacement du binaire. `--autostart-status` affiche l'état entre parenthèses (`Ok`,
  `NotInstalled`, `ExeMissing` ou `HashChanged { .. }`).

## Emplacement des données

| | Linux | Windows |
|---|---|---|
| Paramètres | `~/.config/kernelpulse/settings.json` | `%APPDATA%\kernelpulse\kernelpulse\config\settings.json` |
| Historique | `~/.local/share/kernelpulse/history.sqlite3` | `%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3` |

**Attention** : la migration de la base exécute un `VACUUM` unique sur la base d'historique. Il peut
durer longtemps sur un historique volumineux. Il écrit une copie complète : il a besoin d'un espace
disque libre d'au moins deux fois la taille de la base plus son fichier WAL ; à défaut, la conversion
est reportée à l'ouverture suivante et un avertissement est journalisé. Ne l'interrompez pas et ne
tuez pas le processus pendant qu'il tourne.

## Captures de référence par OS

Les tests de captures de l'interface comparent à des images rangées par système d'exploitation :

- `tests/snapshots/linux/`
- `tests/snapshots/windows/`

Le rendu diffère d'un système à l'autre : une référence Linux ne valide jamais Windows, et réciproquement.
Pour enregistrer ou mettre à jour les références du système courant :

```bash
UPDATE_SNAPSHOTS=true cargo test -p kernelpulse --test ui_snapshots
```

Ne mettez à jour que les références de l'OS sur lequel vous êtes, et relisez les images modifiées avant de les committer.

## Checklist de test manuel (Windows)

Certains comportements dépendent du système réel et ne peuvent pas être prouvés sous Linux (la
compilation croisée prouve seulement que le code compile). Avant toute publication Windows, vérifiez sur
une vraie machine Windows (validation T26), depuis PowerShell à la racine du dépôt.

**Porte de publication** : les mesures Windows sont consignées dans `docs/perf/2026-lot1-windows.md` et
`docs/perf/2026-lot1-windows.fr.md`. Sans budgets Windows tenus, **aucune version n'est publiée**.

### Compilation et mesures

- [ ] `cargo xtask check` est vert sous Windows.
- [ ] Dépôt cloné avec `core.autocrlf=true` : `.gitattributes` force LF ; `cargo xtask install-hooks` installe `scripts/pre-push` et `sh .git/hooks/pre-push` s'exécute sans erreur de fin de ligne (`\r`) ; `cargo test --workspace` est vert sur ce clone.
- [ ] `cargo build --release -p kernelpulse -p kernelpulse-collector` réussit.
- [ ] `cargo xtask bench --target collector --secs 1800` tient les budgets du collecteur : CPU < 0,5 %, RSS < 25 Mo, écritures < 520 Mo par jour (WAL compris). Les 30 minutes couvrent au moins trois écritures sur disque au préréglage par défaut (une toutes les 5 minutes) : avec `--secs 600`, l'extrapolation à la journée est aléatoire.
- [ ] `cargo xtask bench --target gui --secs 600` tient les budgets de l'interface : CPU < 2 %, RSS < 80 Mo.
- [ ] Résultats consignés dans `docs/perf/2026-lot1-windows.md` et `docs/perf/2026-lot1-windows.fr.md` (comparer à `docs/perf/2026-lot1-baseline.md`).
- [ ] Captures de référence Windows enregistrées : `UPDATE_SNAPSHOTS=true cargo test -p kernelpulse --test ui_snapshots` écrit `tests/snapshots/windows/` ; relire les images, puis retirer les attributs `cfg_attr(windows, ignore = ...)` de `crates/kernelpulse/tests/ui_snapshots.rs` et relancer les tests sans `UPDATE_SNAPSHOTS`.
- [ ] Le rendu est correct avec le moteur choisi (glow ou wgpu).

### Démarrage automatique (R5)

- [ ] `--install-autostart` écrit la valeur `Run` avec un chemin entre guillemets ; après fermeture puis réouverture de session, le collecteur tourne.
- [ ] `--install-autostart` est refusé depuis `%TEMP%` et depuis le dossier Téléchargements ; rien n'est écrit.
- [ ] Après remplacement du binaire enregistré, le démarrage suivant signale le changement (`autostart_hash_changed`) dans l'onglet Diagnostic et par une notification ; `--install-autostart` depuis le nouveau binaire l'efface.
- [ ] `--uninstall-autostart` supprime la valeur `Run`.
- [ ] **CR19** : désactivez l'entrée `kernelpulse-collector` dans le Gestionnaire des tâches (Applications de démarrage), puis lancez `--uninstall-autostart` : la valeur `Run` est supprimée malgré tout et `--autostart-status` indique « non installé ».
- [ ] **CR21** : depuis une console PowerShell, `--autostart-status` et `--install-autostart` affichent leur message dans cette console, sans rediriger la sortie (`2>&1 | more`) ; sans console (double-clic, ou démarrage automatique à l'ouverture de session) aucune fenêtre n'apparaît.

### Installation (E11)

Les scripts ont des tests automatiques (`cargo test -p kernelpulse-collector --test setup_scripts`), avec de
faux programmes. À vérifier avec les vrais :

- [ ] `install.ps1 -Autostart` : le raccourci ouvre la fenêtre, « Applications installées » montre KernelPulse avec sa version, et le collecteur tourne après une déconnexion puis une reconnexion.
- [ ] `install.ps1` à nouveau pendant que les deux programmes tournent : ils sont arrêtés, le collecteur est relancé, aucun avertissement `autostart_hash_changed` n'apparaît et les dernières minutes d'historique sont là.
- [ ] Désactivez `kernelpulse-collector` dans le Gestionnaire des tâches (Applications de démarrage), puis `install.ps1` : l'entrée est toujours désactivée, et `--autostart-status` ne montre pas d'empreinte modifiée.
- [ ] Désinstallation depuis « Applications installées », réponse non : les programmes, le raccourci, l'entrée et la valeur `Run` ont disparu ; `%APPDATA%\kernelpulse` et les clés d'API (Gestionnaire d'identification) sont toujours là.
- [ ] Installation, puis `uninstall.ps1 -PurgeData`, sur un compte de test : `%APPDATA%\kernelpulse` et les clés d'API ont disparu aussi.

### Identité et signatures

- [ ] La vérification de signature (WinVerifyTrust) donne `Verified` pour `notepad.exe` (signé par catalogue) et `svchost.exe`, et pas pour un binaire non signé.
- [ ] **R2** : une copie de `svchost.exe` placée dans `%TEMP%` est signalée `Impersonation` ; le vrai `svchost.exe` ne l'est pas.
- [ ] **R5** : `--install-autostart` depuis un dossier où `Everyone` a le droit d'écriture (`icacls <dossier> /grant Everyone:(OI)(CI)M`). Le contrôle Windows des droits d'accès du dossier n'existe pas encore : l'installation doit donc réussir, à consigner (puis `icacls <dossier> /reset`). Depuis `%TEMP%` et depuis `Downloads`, l'installation doit être refusée.

### Lien avec le collecteur et stockage

- [ ] ACL du tube : un autre utilisateur Windows ne peut pas se connecter au tube du collecteur.
- [ ] **CR50 / CR58** : le tube et le fichier de base sont accordés au SID de l'utilisateur, pas aux « droits du propriétaire ». Lancez le collecteur depuis un PowerShell non élevé et l'interface depuis un PowerShell élevé, puis l'inverse : l'interface se connecte chaque fois. `icacls` sur la base affiche le SID de l'utilisateur, pas `CREATOR OWNER` ni `Administrateurs`.
- [ ] **R6** : un faux serveur créé sur le tube est refusé par l'interface (identifiant du processus serveur via `GetNamedPipeServerProcessId` et chemin de l'exécutable vérifiés).
- [ ] **R4** : `icacls "%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3"` n'indique que le propriétaire.
- [ ] **T23-03** : `icacls "%APPDATA%\kernelpulse\kernelpulse\data"` n'indique que le propriétaire, y compris quand le dossier existait déjà (créé par une ancienne version) et était ouvert à d'autres utilisateurs. Un dossier choisi par `KERNELPULSE_DATA_DIR` et modifiable par d'autres utilisateurs n'est pas resserré et n'est pas encore signalé sous Windows (la vérification ne lit que les droits Unix) : à contrôler à la main.

### Actions et interface

- [ ] Changement de priorité : dans le panneau de détails d'un processus, réglez le curseur de priorité (valeur `nice` Unix de -20 à 19) puis cliquez sur Appliquer. Le message « Priorité de <pid> réglée à <valeur> » apparaît et la classe de priorité affichée dans le Gestionnaire des tâches change (<= -15 Haute, -14 à -1 Supérieure à la normale, 0 Normale, 1 à 14 Inférieure à la normale, au-delà Faible).
- [ ] **R7** : la fermeture de `lsass.exe` demande de saisir le nom du processus ; annuler, ne pas confirmer.
- [ ] Des notifications de bureau apparaissent pour un problème détecté. **CR20** (connu, non traité) : l'étiquette de l'expéditeur du toast affiche « Windows PowerShell » au lieu de KernelPulse, faute d'identifiant d'application (AUMID) enregistré ; notez ce que vous voyez, ce n'est pas bloquant.
- [ ] Ligne de temps : les panneaux CPU, mémoire et disque sont tracés ; le panneau Réseau dit « Aucune donnée enregistrée » et aucune bande d'inactivité n'est tracée (ni l'un ni l'autre n'est enregistré pour l'instant).
- [ ] Diagnostic complet : l'onglet Diagnostic (mode Avancé) montre l'état du système et les avertissements du collecteur, dit quand il a été lu, et **Relire** et **Copier le rapport de diagnostic** fonctionnent. Les températures disent que Windows ne les donne qu'aux administrateurs.
- [ ] Réglages : bouger un curseur ou quitter un champ applique et enregistre tout de suite (pas de bouton Enregistrer) ; rendre le fichier de réglages en lecture seule affiche « Vos modifications ne sont pas encore enregistrées. » avec **Réessayer** ; raccourcir une durée de rétention demande une confirmation.
- [ ] Période affichée : la liste des périodes est commune au mode simple, à l'onglet Processus et à l'onglet Historique ; une période plus longue que la rétention est grisée avec sa raison ; la bande d'aperçu déplace et redimensionne la fenêtre à la souris et au clavier ; les étiquettes suivent le fuseau horaire de Windows.

### Démarrage du collecteur, GPU et accès (lot 2)

- [ ] **E2, bouton de démarrage** : sans collecteur, le bandeau donne l'heure du dernier enregistrement et propose **Démarrer le collecteur** ; le clic le lance, le bandeau disparaît, et le collecteur continue après la fermeture de la fenêtre.
- [ ] **E2, échec** : renommez `kernelpulse-collector.exe` à côté de l'interface et cliquez sur le bouton : le bandeau dit qu'il est introuvable dans le dossier, et quoi faire ensuite.
- [ ] **E2, trace d'arrêt** : arrêtez le collecteur par Ctrl+C dans une console, par une fermeture de session, et en le tuant dans le Gestionnaire des tâches. `collector.log` (dans le dossier de données) donne la raison pour les deux premiers et, après le kill, le démarrage suivant journalise que le collecteur précédent ne s'est pas arrêté proprement, avec l'heure de son dernier enregistrement.
- [ ] **E6, GPU** : sur une machine avec un GPU, lancez une vidéo ou un jeu : la colonne GPU de l'onglet Processus montre le programme, la jauge de l'en-tête bouge et la courbe GPU du panneau de détails suit. Sur une machine sans compteurs GPU, les cellules montrent un tiret, pas 0. « Microsoft Basic Render Driver » et un NPU ne sont pas comptés.
- [ ] **E7, accès** : utilisez la caméra (Caméra Windows) et le microphone (Enregistreur vocal) : la liste simple montre l'icône (et le point pendant l'usage) sur cette application ; l'onglet Diagnostic signale ces mesures comme **Limitée**, avec la raison sur les applications Windows intégrées ou du Store. La tuile Connexions d'une application ayant des connexions ouvertes n'est pas à 0, et le débit réseau dit « Non mesuré ».

### Visite guidée et fin de session

- [ ] La visite guidée est lisible en haute densité d'affichage (échelle 150 % et 200 %) : la carte n'est pas coupée, son texte passe à la ligne, le contour suit l'élément.
- [ ] Avec un lecteur d'écran (Narrateur ou NVDA) : la carte est annoncée avec son étape (« Visite guidée, étape N sur M, <titre> »), ses trois boutons ont un nom, et le clavier (flèches, Entrée, Échap) fait avancer la visite.
- [ ] **Vidage à la fermeture de session (W4)** : collecteur lancé et des mesures en attente en mémoire, fermez la session ou redémarrez Windows. À la réouverture, les dernières mesures avant la fermeture sont dans l'historique (rien de plus ancien qu'un délai d'écriture ne manque).
- [ ] La carte de la visite n'est pas masquée par la barre des tâches, quelle que soit sa position (bas, haut, côté) et en masquage automatique.

### IA et secrets

- [ ] Aller-retour du trousseau : `cargo test -p kernelpulse-ai -- --ignored` (le test `#[ignore]` de `crates/kernelpulse-ai/tests/keys.rs`) réussit sur le Gestionnaire d'informations d'identification Windows, et la clé n'est jamais affichée dans l'interface.
- [ ] **CR25** : avec la CLI Claude Code installée sous la forme `claude.cmd` dans un dossier dont le chemin contient des espaces (par exemple `C:\Users\Jean Dupont\AppData\Roaming\npm`), une analyse IA avec le fournisseur Claude Code CLI s'exécute et renvoie un rapport.
- [ ] Job Object : un processus enfant lancé par la CLI Claude Code est tué avec tout son arbre au dépassement du délai.
- [ ] Revérifier `claude --help` : les options utilisées par `crates/kernelpulse-ai/src/claude_cli.rs` existent toujours et se comportent comme enregistré par le spike de T09.
- [ ] Analyse IA réelle de bout en bout avec chacun des trois fournisseurs : Claude API, Gemini API et Claude Code CLI. Le fichier est affiché et masqué avant l'envoi.

### Sur les deux PC

- [ ] Linux : la même analyse IA réelle avec les trois fournisseurs, et l'aller-retour du trousseau Secret Service (`cargo test -p kernelpulse-ai -- --ignored`).
- [ ] L'antivirus reste activé : KernelPulse ne désactive ni ne modifie aucune protection.
