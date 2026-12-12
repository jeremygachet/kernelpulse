[English](README.md) | Français

# KernelPulse

## KernelPulse n'est pas un antivirus

**KernelPulse n'est pas un antivirus. Il observe l'activité de votre ordinateur et vous aide à la comprendre, mais il ne détecte pas, ne bloque pas et ne supprime pas les logiciels malveillants. Gardez votre antivirus activé.**

C'est un **outil de diagnostic** : il ne remplace pas la protection installée sur votre machine.

- Une **signature valide de l'éditeur** (badge « Vérifié ») ne garantit pas qu'un programme est sans danger.
- Le rapport de l'IA **peut se tromper** : ne désactivez jamais une protection sur la seule foi de cette analyse.
- Devant un programme suspect, **analysez-le avec votre antivirus** plutôt que de vous fier à KernelPulse.

Gestionnaire de processus **graphique**, **multiplateforme** (Ubuntu / Windows) et **léger**, écrit en Rust,
inspiré de htop, avec historique persistant, détection de processus problématiques et analyse IA facultative.
Il s'adresse à l'utilisateur avancé d'un poste de travail : lisible, expliqué, et le plus léger possible pour la machine.

> État : pré-version. Aucune version n'est encore publiée ; Windows est compilé et contrôlé, et ses
> budgets de ressources doivent être mesurés sur une vraie machine avant toute publication (voir [docs/RELEASE.fr.md](docs/RELEASE.fr.md)).

> Analyse comparative des outils existants (htop, btop, bottom, glances, atop, below,
> Process Explorer, System Informer…) et roadmap : [docs/ANALYSIS.fr.md](docs/ANALYSIS.fr.md).

## Deux programmes

| Programme | Rôle |
|---|---|
| `kernelpulse-collector` | Petit collecteur d'arrière-plan **sans fenêtre**, seul écrivain de l'historique. Il échantillonne lentement (toutes les 5 s par défaut), détecte les problèmes, enregistre l'historique et envoie les notifications de bureau. Il peut démarrer avec votre session (démarrage automatique). |
| `kernelpulse` | L'**interface graphique**. Elle se connecte au collecteur par IPC local et affiche ce qu'il échantillonne. Sans collecteur, elle fonctionne seule pour l'affichage, **sans enregistrer d'historique**, et un bandeau le signale. |

Le collecteur est lancé avec la session de l'utilisateur, pas comme service système.

## Fonctionnalités

| Domaine | Ce qui est disponible |
|---|---|
| **Modes Simple et Avancé** | **Simple** : une ligne de temps, une ligne par application avec une fiche en langage courant (ce que c'est, son éditeur, son impact) et un fil d'alertes. **Avancé** : la vue complète façon htop ci-dessous. Choisi au premier lancement, modifiable en un clic |
| **Vue htop** (Avancé) | Jauges CPU par cœur, mémoire, swap, charge, uptime ; table triable (PID, utilisateur, nice, état, CPU, mémoire, threads, E/S disque, durée, commande) ; filtre incrémental ; vue arborescente ; graphe CPU / mémoire global |
| **Ligne de temps** | Courbes interactives CPU, mémoire, disque et réseau sur la même période ; sélection d'un instant ou zoom sur une plage ; l'infobulle nomme l'application à l'origine d'un pic ; les périodes d'inactivité sont hachurées (Windows) |
| **Identification lisible** | Les programmes système connus et les applications installées sont nommés en langage courant, avec leur éditeur et un badge (Vérifié, Via paquet, Non signé, Inconnu). Un nom système connu lancé depuis le mauvais endroit ou signé par le mauvais éditeur est signalé |
| **Actions** | Terminer, tuer, interrompre, recharger (SIGHUP), suspendre / reprendre ; changement de priorité (`nice` sous Linux, classe de priorité sous Windows) ; tout un arbre de processus ou toutes les instances d'un programme ; confirmation systématique, avec saisie du nom pour les programmes protégés ; la cible est revérifiée pour ne jamais atteindre un PID réutilisé |
| **Détail d'un processus** | Identité complète, graphes CPU / mémoire / disque sur la fenêtre glissante, anomalies actives |
| **Problèmes** | Détection en temps réel : CPU soutenu, mémoire excessive, **fuite mémoire** (régression linéaire), zombie, blocage I/O (état D), tempête d'I/O, **boucle de crash**, explosion d'enfants (fork bomb), **usurpation** d'un nom système, et **nouvelle application** vue pour la première fois sur cette machine (l'alerte suggère de l'analyser avec votre antivirus). Seuils réglables |
| **Notifications** | Notifications de bureau pour les problèmes critiques et les avertissements du collecteur, au plus une par programme toutes les 15 minutes, sans jamais contenir de ligne de commande ; désactivables |
| **Historique** | Base SQLite locale : courbes système, plus gros consommateurs, courbe d'un programme, journal des démarrages / arrêts, anomalies passées. **Rétention** par type de donnée avec préréglages (Léger, Standard, Long terme) ou durées personnalisées, agrégation progressive (brut, par minute, par heure) et plafond de taille |
| **Onglet Diagnostic** | Inventaire matériel (processeurs, mémoire), activité (CPU, mémoire, disques, réseau), métriques que ce système peut fournir, santé du collecteur et de la base d'historique, état du fournisseur IA, et rapport copiable |
| **Analyse IA** | Dossier contexte (identité, commande **avec secrets masqués**, arborescence, historique, anomalies) affiché avant envoi, puis diagnostic : identification, diagnostic, risques, actions recommandées. Trois fournisseurs : API Claude, API Gemini, Claude Code CLI |
| **Interface** | Français et anglais, changement en un clic appliqué immédiatement (par défaut : la langue du système) ; thème sombre, clair ou système ; taille du texte réglable |

Raccourcis : `F3` / `Ctrl+F` rechercher · `F5` arbre · `F6` inverser le tri · `Suppr` terminer · `F9` tuer ·
clic droit sur une ligne pour le menu d'actions.

## Installation

KernelPulse se compile depuis les sources. Prérequis : Rust (la version est épinglée par
`rust-toolchain.toml`, installée automatiquement par rustup).

**Ubuntu** : dépendances de fenêtrage et de trousseau :

```bash
sudo apt install build-essential pkg-config libxkbcommon-dev libgtk-3-dev libdbus-1-dev
```

**Windows** : Visual Studio Build Tools (charge de travail « Développement Desktop en C++ »).

Compilez les deux programmes, puis lancez l'interface :

```bash
cargo build --release -p kernelpulse -p kernelpulse-collector
./target/release/kernelpulse
```

Pour enregistrer l'historique, lancez aussi le collecteur, depuis son emplacement définitif (jamais depuis
un dossier temporaire ou de téléchargements), et au besoin faites-le démarrer avec votre session :

```bash
./target/release/kernelpulse-collector                      # le lancer maintenant
./target/release/kernelpulse-collector --install-autostart  # le démarrer avec votre session
./target/release/kernelpulse-collector --autostart-status
./target/release/kernelpulse-collector --uninstall-autostart
```

Le démarrage automatique refuse les emplacements risqués et enregistre le SHA-256 de l'exécutable : un
changement ultérieur est signalé dans l'onglet Diagnostic et par une notification. Détails, commandes Windows
et récupération : [docs/BUILD.fr.md](docs/BUILD.fr.md). Pour un essai rapide pendant le développement,
`cargo run --release -p kernelpulse` lance l'interface seule.

## Analyse IA

L'analyse est facultative et jamais automatique. Dans *Paramètres*, choisissez un fournisseur :

| Fournisseur | Ce qu'il faut |
|---|---|
| **API Claude** (Anthropic) | Une clé d'API ; modèle `claude-opus-5-5` par défaut, modifiable |
| **API Gemini** (Google) | Une clé d'API ; modèle `gemini-2.5-pro` par défaut, modifiable |
| **Claude Code CLI** | La commande `claude` installée localement (aucune clé dans KernelPulse). Elle s'exécute avec tous les outils désactivés, depuis un dossier vide, le dossier arrivant sur son entrée standard |

Les clés d'API sont conservées dans le **trousseau du système d'exploitation** (Secret Service sous Linux,
Gestionnaire d'informations d'identification sous Windows), jamais dans un fichier, la base ou un journal.
Les variables d'environnement `ANTHROPIC_API_KEY` et `GEMINI_API_KEY` ne servent que de repli en lecture seule
quand aucune clé n'est enregistrée. Un bouton *Tester la connexion* vérifie le fournisseur.

Rien n'est envoyé automatiquement : on prépare le dossier, on le relit, puis on clique sur « Envoyer ».
L'IA peut se tromper : ne désactivez jamais une protection (antivirus, pare-feu, mises à jour) sur la seule foi de son analyse.
Les valeurs sensibles de la ligne de commande (`--password`, `TOKEN=`, identifiants dans les URL,
jetons longs, `-H "Authorization: ..."`, `-u utilisateur:mot_de_passe`, `-p<mot_de_passe>`) et les
noms d'utilisateur dans les chemins sont masqués au mieux (un secret sous une forme inhabituelle peut
passer : relisez le dossier avant l'envoi), avant tout envoi et avant toute écriture en base ;
les variables d'environnement ne sont jamais transmises. Les noms, chemins et arguments de processus sont traités
comme des données non fiables : ils sont enfermés et échappés dans le dossier, jamais obéis, et aucun bouton d'action
n'est jamais construit à partir d'un rapport IA. Le repli automatique côté serveur (`fallbacks`) est activé si le modèle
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
├── kernelpulse-collector/  collecteur d'arrière-plan sans fenêtre (binaire `kernelpulse-collector`)
└── kernelpulse/            interface egui (bibliothèque + binaire `kernelpulse`)
xtask/                      outils locaux : `cargo xtask check`, `bench`…
```

Le collecteur est le seul écrivain de la base d'historique. L'interface la lit par sa propre connexion SQLite
en lecture seule (mode WAL) et parle au collecteur par IPC local (un socket Unix sous Linux, un tube nommé
réservé à votre utilisateur sous Windows) ; elle vérifie que le programme derrière le socket est bien le collecteur.
Voir [docs/security/2026-lot1.fr.md](docs/security/2026-lot1.fr.md) pour la revue de sécurité et [SECURITY.fr.md](SECURITY.fr.md) pour signaler une vulnérabilité.

## Développement

```bash
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
```

Il n'y a pas de CI : chaque compilation et chaque contrôle s'exécutent localement. Lancez
`cargo xtask check` avant chaque commit ; voir [docs/BUILD.fr.md](docs/BUILD.fr.md) pour les
prérequis (Ubuntu et Windows), la compilation de production, les benchs et les captures de référence.

## Licence

KernelPulse est distribué sous la [licence Apache 2.0](LICENSE). Voir aussi [NOTICE](NOTICE).
