[English](README.md) | Français

# KernelPulse

## KernelPulse n'est pas un antivirus

**KernelPulse n'est pas un antivirus. Il observe l'activité de votre ordinateur et vous aide à la comprendre, mais il ne détecte pas, ne bloque pas et ne supprime pas les logiciels malveillants. Gardez votre antivirus activé.**

C'est un **outil de diagnostic** : il ne remplace pas la protection installée sur votre machine.

- Une **signature valide de l'éditeur** (badge « Vérifié ») ne garantit pas qu'un programme est sans danger.
- Le rapport de l'IA **peut se tromper** : ne désactivez jamais une protection sur la seule foi de cette analyse.
- Devant un programme suspect, **analysez-le avec votre antivirus** plutôt que de vous fier à KernelPulse.

Gestionnaire de processus **graphique** et **multiplateforme** (Ubuntu / Windows) écrit en Rust,
inspiré de htop, avec historique persistant, détection de processus problématiques et analyse IA.

> Analyse comparative des outils existants (htop, btop, bottom, glances, atop, below,
> Process Explorer, System Informer…) et roadmap : [docs/ANALYSIS.fr.md](docs/ANALYSIS.fr.md).

## Fonctionnalités

| Domaine | Ce qui est disponible |
|---|---|
| **Vue htop** | Jauges CPU par cœur, mémoire, swap, charge, uptime ; table triable (PID, utilisateur, nice, état, CPU, mémoire, threads, E/S disque, durée, commande) ; filtre incrémental ; vue arborescente ; graphe CPU / mémoire global |
| **Actions** | Terminer, tuer, interrompre, recharger (SIGHUP), suspendre / reprendre ; changement de priorité (`nice` sous Linux, classe de priorité sous Windows) ; confirmation systématique |
| **Détail d'un processus** | Identité complète, graphes CPU / mémoire / disque sur la fenêtre glissante, anomalies actives |
| **Problèmes** | Détection en temps réel : CPU soutenu, mémoire excessive, **fuite mémoire** (régression linéaire), zombie, blocage I/O (état D), tempête d'I/O, **boucle de crash**, explosion d'enfants (fork bomb) — seuils réglables |
| **Historique** | Base SQLite locale : courbes système sur 1 h / 6 h / 24 h / 7 j, plus gros consommateurs, courbe d'un programme, journal des démarrages / arrêts, anomalies passées ; rétention configurable |
| **Analyse IA** | Dossier contexte (identité, commande **avec secrets masqués**, arborescence, historique, anomalies) affiché avant envoi, puis diagnostic de Claude : identification, diagnostic, risques, actions recommandées |

Raccourcis : `F3` / `Ctrl+F` rechercher · `F5` arbre · `F6` inverser le tri · `Suppr` terminer · `F9` tuer ·
clic droit sur une ligne pour le menu d'actions.

## Installation

Prérequis : Rust (la version est épinglée par `rust-toolchain.toml`, installée automatiquement par rustup).

**Ubuntu** — dépendances de fenêtrage :

```bash
sudo apt install build-essential pkg-config libxkbcommon-dev libgtk-3-dev
```

**Windows** — Visual Studio Build Tools (charge de travail « Développement Desktop en C++ »).

```bash
cargo run --release -p kernelpulse
```

## Analyse IA

L'analyse utilise l'API Anthropic (modèle `claude-opus-5-5` par défaut, modifiable dans *Paramètres*).

```bash
export ANTHROPIC_API_KEY=sk-ant-...   # PowerShell : $env:ANTHROPIC_API_KEY="sk-ant-..."
```

Rien n'est envoyé automatiquement : on prépare le dossier, on le relit, puis on clique sur « Envoyer ».
L'IA peut se tromper : ne désactivez jamais une protection (antivirus, pare-feu, mises à jour) sur la seule foi de son analyse.
Les valeurs sensibles de la ligne de commande (`--password`, `TOKEN=`, identifiants dans les URL,
jetons longs, `-H "Authorization: ..."`, `-u utilisateur:mot_de_passe`, `-p<mot_de_passe>`) et les
noms d'utilisateur dans les chemins sont masqués au mieux (un secret sous une forme inhabituelle peut
passer : relisez le dossier avant l'envoi) ; les variables d'environnement ne sont jamais transmises. Le repli automatique côté serveur (`fallbacks`) est activé si le modèle
principal décline une requête.

## Données locales

| | Linux | Windows |
|---|---|---|
| Paramètres | `~/.config/kernelpulse/settings.json` | `%APPDATA%\kernelpulse\kernelpulse\config\settings.json` |
| Historique | `~/.local/share/kernelpulse/history.sqlite3` | `%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3` |

## Architecture

```
crates/
├── kernelpulse-core/       sans interface ni runtime async : seule crate autorisée à contenir de l'`unsafe`
│   └── src/
│       ├── model.rs        types partagés (ProcInfo, SystemStats, Snapshot…)
│       ├── config.rs       paramètres, seuils, types de paramètres partagés (JSON)
│       ├── sampler.rs      échantillonnage du système (sysinfo), horloge injectable
│       ├── history/        tampon circulaire en mémoire, persistance SQLite (WAL), requêtes
│       ├── analyzer.rs     règles de détection (fonctions pures, testées)
│       ├── actions.rs      signaux et priorité
│       ├── redact.rs       masquage des secrets (avant tout appel IA et toute écriture en base)
│       ├── ipc/            messages entre le collecteur et l'interface
│       ├── retention.rs    politique de rétention ; diag/, identity/ : diagnostic, identification des programmes
│       └── platform/       tous les appels système (libc / Win32), seul code `unsafe`
├── kernelpulse-ai/         fournisseurs IA (Claude, Gemini, Claude Code CLI), dossier, stockage des clés
├── kernelpulse-collector/  collecteur d'arrière-plan sans fenêtre
└── kernelpulse/            interface egui (bibliothèque + binaire)
xtask/                      outils locaux : `cargo xtask check`, `bench`…
```

Pendant le lot 1, l'interface échantillonne encore le système elle-même (`ui/live.rs`) ; le
collecteur prend le relais une fois l'IPC en place. L'interface lit la base d'historique par sa propre
connexion SQLite (mode WAL).

## Développement

```bash
cargo test
cargo clippy --all-targets
cargo fmt
```

Il n'y a pas de CI : chaque compilation et chaque contrôle s'exécutent localement. Lancez
`cargo xtask check` avant chaque commit ; voir [docs/BUILD.fr.md](docs/BUILD.fr.md) pour les
prérequis (Ubuntu et Windows), la compilation de production, les benchs et les captures de référence.

## Licence

KernelPulse est distribué sous la [licence Apache 2.0](LICENSE). Voir aussi [NOTICE](NOTICE).
