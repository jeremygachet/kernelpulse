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

### Windows

Installez **Visual Studio Build Tools** avec la charge de travail « Développement Desktop en C++ »,
puis [rustup](https://rustup.rs). La version de Rust reste épinglée par `rust-toolchain.toml`.

## Commandes

Lancez tout depuis la racine du dépôt.

```bash
# Barrière qualité : docs, fmt, clippy, vérification Windows, tests, deny, audit, couverture
cargo xtask check
cargo xtask check --fast      # sous-ensemble plus rapide, pour la boucle de développement
cargo xtask check --offline   # sans accès réseau (pas de mise à jour de la base des avis de sécurité)

# Binaires de production de l'interface et du collecteur
cargo build --release -p kernelpulse -p kernelpulse-collector

# Benchmark des ressources du collecteur et de l'interface (sous Linux sans écran : xvfb)
cargo xtask bench
```

Sous Linux sans écran, préfixez les tests d'interface et les benchs par `xvfb-run` :

```bash
xvfb-run -a cargo xtask bench
```

## Démarrage automatique

Le collecteur peut démarrer avec la session. L'installation est sûre par conception : elle refuse
de s'installer depuis un dossier temporaire, de téléchargements ou inscriptible par tous, et
enregistre le SHA-256 de l'exécutable pour signaler toute modification ultérieure.

- **Linux** : une entrée de bureau dans `~/.config/autostart`.
- **Windows** : une valeur dans la clé `Run` de l'utilisateur (chemin entre guillemets).

## Emplacement des données

| | Linux | Windows |
|---|---|---|
| Paramètres | `~/.config/kernelpulse/settings.json` | `%APPDATA%\kernelpulse\kernelpulse\config\settings.json` |
| Historique | `~/.local/share/kernelpulse/history.sqlite3` | `%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3` |

**Attention** : la migration de la base exécute un `VACUUM` unique sur la base d'historique. Il peut
durer longtemps sur un historique volumineux et a besoin d'un espace disque libre de l'ordre de la
taille de la base. Ne l'interrompez pas et ne tuez pas le processus pendant qu'il tourne.

## Captures de référence par OS

Les tests de captures de l'interface comparent à des images rangées par système d'exploitation :

- `tests/snapshots/linux/`
- `tests/snapshots/windows/`

Le rendu diffère d'un système à l'autre : une référence Linux ne valide jamais Windows, et réciproquement.
Pour enregistrer ou mettre à jour les références du système courant :

```bash
UPDATE_SNAPSHOTS=1 cargo test -p kernelpulse
```

Ne mettez à jour que les références de l'OS sur lequel vous êtes, et relisez les images modifiées avant de les committer.

## Checklist de test manuel (Windows)

Certains comportements dépendent du système réel et ne peuvent pas être prouvés sous Linux.
Avant toute publication Windows, vérifiez sur une vraie machine Windows (validation T26) :

- [ ] `cargo build --release -p kernelpulse -p kernelpulse-collector` réussit sous Windows.
- [ ] Démarrage automatique : l'entrée est écrite dans la clé `Run` de l'utilisateur avec un chemin entre guillemets, et le collecteur démarre à l'ouverture de session.
- [ ] Le démarrage automatique refuse une installation depuis un dossier temporaire, de téléchargements ou inscriptible par tous.
- [ ] La vérification de signature (WinVerifyTrust) donne le résultat attendu « Vérifié » sur des binaires signés et non signés.
- [ ] Le tube collecteur ↔ interface est réservé à l'utilisateur courant (ACL) et refuse un faux collecteur.
- [ ] Le trousseau stocke la clé IA et la clé n'est jamais affichée dans l'interface.
- [ ] Job Object : un processus enfant lancé par la CLI IA est tué au dépassement du délai.
- [ ] Des notifications de bureau apparaissent pour un problème détecté.
- [ ] Le rendu est correct avec le moteur choisi (glow ou wgpu) et les captures correspondent aux références Windows.
- [ ] Les budgets de ressources (CPU, RSS, écritures disque) sont tenus sous Windows : c'est la porte de publication.
- [ ] Une analyse IA réelle fonctionne de bout en bout, et le fichier est affiché et masqué avant envoi.
- [ ] L'antivirus reste activé : KernelPulse ne désactive ni ne modifie aucune protection.
