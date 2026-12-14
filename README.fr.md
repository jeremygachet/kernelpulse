[English](README.md) | Français

# KernelPulse : un moniteur de processus et gestionnaire de tâches léger et open source pour Windows et Linux

![Licence : Apache-2.0](https://img.shields.io/badge/licence-Apache--2.0-blue)
![Langage : Rust](https://img.shields.io/badge/langage-Rust-orange)
![Interface : egui](https://img.shields.io/badge/interface-egui-purple)
![Plateformes : Windows et Linux](https://img.shields.io/badge/plateformes-Windows%20%7C%20Linux-lightgrey)
![État : pré-version](https://img.shields.io/badge/%C3%A9tat-pr%C3%A9--version-yellow)

**KernelPulse est un moniteur de processus et gestionnaire de tâches gratuit et open source pour Windows 10/11 et Linux, écrit en Rust avec la bibliothèque graphique egui.** Il s'adresse à l'utilisateur avancé d'un poste de travail : il montre ce que fait chaque programme, le nomme en langage clair, enregistre un historique local dans SQLite et vous alerte sur les applications nouvelles ou usurpées. Il est conçu pour être léger pour la machine, local d'abord et respectueux de la vie privée ; l'analyse par IA est facultative et jamais automatique.

> **KernelPulse n'est pas un antivirus.** Il observe l'activité de votre ordinateur et vous aide à la comprendre, mais il ne détecte pas, ne bloque pas et ne supprime pas les logiciels malveillants. Gardez votre antivirus activé.
>
> - Une **signature valide de l'éditeur** (badge « Vérifié ») ne garantit pas qu'un programme est sans danger.
> - Le rapport de l'IA **peut se tromper** : ne désactivez jamais une protection sur la seule foi de cette analyse.
> - Devant un programme suspect, **analysez-le avec votre antivirus** plutôt que de vous fier à KernelPulse.

## Chiffres clés

| | |
|---|---|
| **Ce que c'est** | Moniteur de processus, gestionnaire de tâches et outil de diagnostic avec historique persistant |
| **Licence** | [Apache-2.0](LICENSE) |
| **Langage et interface** | Rust (édition 2024, toolchain 1.97), [egui](https://github.com/emilk/egui) via eframe |
| **Plateformes** | Linux (développé et mesuré sur Ubuntu 26.04, GNOME sous Wayland) ; Windows 10/11 (compile et passe les contrôles locaux, validation manuelle sur une vraie machine en attente) |
| **Stockage** | Base SQLite locale (mode WAL) ; rien ne quitte votre machine sauf si vous envoyez vous-même une analyse IA |
| **Programmes** | `kernelpulse` (interface graphique) et `kernelpulse-collector` (petit collecteur d'arrière-plan sans fenêtre) |
| **Langues de l'interface** | Anglais et français |
| **État** | Pré-version (lot 1). Aucun binaire publié pour l'instant : compilation depuis les sources |
| **Budgets de ressources** | Collecteur : CPU < 0,5 %, RSS < 25 Mo, écritures < 520 Mo/jour (fixé d'abord à 50, révisé après mesure : voir la FAQ ci-dessous). Interface : CPU < 2 %, RSS < 80 Mo. **Pas encore tenus sous Linux** (voir [Quelle charge CPU et RAM ?](#quelle-charge-cpu-et-ram-)) |
| **CI** | Aucune : chaque compilation et chaque contrôle s'exécute en local, sous Linux et sous Windows |

## Fonctionnalités

### Deux modes

- **Mode Simple** : une frise chronologique, une ligne par application avec une fiche en langage clair (ce que c'est, son éditeur, son impact) et un fil d'alertes.
- **Mode Avancé** : la vue complète façon htop, avec jauges CPU par cœur, mémoire, swap, charge moyenne, durée de fonctionnement et tableau de processus triable.
- Choisi au premier lancement, modifiable en un clic.

### Surveillance et historique

- **Tableau des processus** (Avancé) : PID, utilisateur, nice, état, CPU, mémoire, threads, E/S disque, durée, commande ; filtre incrémental ; vue en arbre parent/enfant.
- **Frise chronologique** : courbes interactives du CPU, de la mémoire, du disque et du réseau sur la même période ; sélection d'un instant ou zoom sur une plage ; l'infobulle nomme l'application à l'origine d'un pic.
- **Collecteur sans fenêtre** : échantillonne toutes les 5 s par défaut, enregistre l'historique, détecte les problèmes et envoie les notifications de bureau. Il peut démarrer avec votre session.
- **Historique SQLite** : courbes système, plus gros consommateurs, courbe d'un programme, journal des démarrages et arrêts, anomalies passées.
- **Rétention** : par type de donnée, avec des préréglages (Léger, Standard, Long terme) ou des durées personnalisées, agrégation progressive (brut, par minute, par heure) et plafond de taille.

### Alertes et identification

- **Identification conviviale des applications** : les programmes système connus et les applications installées sont nommés en langage clair, avec leur éditeur et un badge (Vérifié, Empaqueté, Non signé, Inconnu).
- **Alerte nouvelle application** : un programme vu pour la première fois sur cette machine est signalé, avec la suggestion de l'analyser avec votre antivirus.
- **Alerte usurpation** : un nom de programme système connu qui s'exécute depuis le mauvais emplacement ou est signé par le mauvais éditeur est signalé.
- **Détection de problèmes** : CPU soutenu, mémoire excessive, fuite mémoire (régression linéaire), zombie, E/S bloquées (état D), tempête d'E/S, boucle de plantage, explosion de processus enfants. Seuils réglables.
- **Notifications de bureau** pour les problèmes critiques et les avertissements du collecteur : au plus une par programme toutes les 15 minutes, sans jamais contenir de ligne de commande, désactivables.

### Onglet Diagnostic et actions

- **Onglet Diagnostic** : inventaire matériel (processeurs, mémoire), activité (CPU, mémoire, disques, réseau), métriques que ce système peut fournir, santé du collecteur et de la base d'historique, état du fournisseur d'IA et rapport copiable.
- **Actions** : terminer, tuer, interrompre, recharger (SIGHUP), suspendre et reprendre ; changement de priorité (`nice` sous Linux, classe de priorité sous Windows) ; un arbre de processus entier ou toutes les instances d'un programme. Chaque action demande confirmation (nom à saisir pour les programmes protégés), et la cible est revérifiée pour ne jamais atteindre un PID réutilisé.
- **Interface** : anglais et français, thème sombre, clair ou système, taille de texte réglable.

Raccourcis : `F1` aide, `F3` / `Ctrl+F` recherche, `F5` arbre, `F6` inverser le tri, `Suppr` terminer, `F9` tuer.

Clic droit sur une ligne pour le menu d'actions. L'utilisation de KernelPulse, pas à pas, est décrite dans le [guide d'utilisation](docs/USER-GUIDE.fr.md) ; les deux programmes répondent à `--help` et `--version`. La liste complète des fonctionnalités et leur état se trouvent dans [docs/FEATURES.fr.md](docs/FEATURES.fr.md).

## Comparaison

| | KernelPulse | Gestionnaire des tâches Windows | htop / btop | Process Explorer | Moniteur système GNOME |
|---|---|---|---|---|---|
| Open source | Oui (Apache-2.0) | Non | Oui | Non (gratuiciel Sysinternals) | Oui |
| Windows | Oui | Oui | Non (portages btop non officiels) | Oui | Non |
| Linux | Oui | Non | Oui | Non | Oui |
| Interface | Graphique (egui) | Graphique | Terminal | Graphique | Graphique (GTK) |
| Collecteur d'arrière-plan avec historique SQLite | Oui | Non | Non | Non | Non |
| Badges d'éditeur et de signature | Oui | Non | Non | Colonnes éditeur et signature | Non |
| Alertes nouvelle application et usurpation | Oui | Non | Non | Non (les nouveaux processus sont brièvement surlignés) | Non |
| Analyse IA facultative d'un processus | Oui (Claude, Gemini ou Claude Code CLI) | Non | Non | Non | Non |

Le Gestionnaire des tâches ne conserve qu'un « Historique des applications » cumulé et limité, pas un historique interrogeable.

Ce tableau décrit les fonctionnalités par défaut de chaque outil en décembre 2026, à notre connaissance. Ces outils sont matures et excellents dans leur domaine. KernelPulse est plus jeune, en pré-version, et ne les remplace pas pour tous les usages : htop et btop restent de meilleurs choix dans un terminal via SSH, et Process Explorer va plus loin sur les mécanismes internes de Windows.

L'étude comparative plus complète (htop, btop, bottom, glances, atop, below, Process Explorer, System Informer) est dans [docs/ANALYSIS.fr.md](docs/ANALYSIS.fr.md).

## Installation et compilation depuis les sources

Aucun binaire n'est publié pour l'instant. KernelPulse se compile depuis les sources. La version de Rust est fixée par `rust-toolchain.toml` et installée automatiquement par [rustup](https://rustup.rs).

**Ubuntu** : installez les dépendances de fenêtrage et de trousseau.

```bash
sudo apt install build-essential pkg-config libxkbcommon-dev libgtk-3-dev libdbus-1-dev
```

**Windows** : installez Visual Studio Build Tools (charge de travail « Développement Desktop en C++ »), puis rustup.

Compilez les deux programmes :

```bash
cargo build --release -p kernelpulse -p kernelpulse-collector
```

Les binaires sont écrits dans `target/release/`. Les prérequis complets, les benchmarks et les commandes Windows sont dans [docs/BUILD.fr.md](docs/BUILD.fr.md).

## Utilisation

Lancez l'interface :

```bash
./target/release/kernelpulse
```

Sans collecteur, l'interface fonctionne seule pour l'affichage, **sans enregistrer d'historique**, et un bandeau le signale. Pour enregistrer l'historique, lancez aussi le collecteur, depuis son emplacement définitif (jamais depuis un dossier temporaire ou de téléchargements) :

```bash
./target/release/kernelpulse-collector                      # le lancer maintenant
./target/release/kernelpulse-collector --install-autostart  # le démarrer avec votre session
./target/release/kernelpulse-collector --autostart-status
./target/release/kernelpulse-collector --uninstall-autostart
```

Le collecteur démarre avec votre session utilisateur, pas comme service système. Le démarrage automatique refuse les emplacements dangereux et enregistre le SHA-256 de l'exécutable : un changement ultérieur est signalé dans l'onglet Diagnostic et par une notification. Les étapes de récupération et les commandes Windows sont dans [docs/BUILD.fr.md](docs/BUILD.fr.md).

Emplacements des données :

| | Linux | Windows |
|---|---|---|
| Paramètres | `~/.config/kernelpulse/settings.json` | `%APPDATA%\kernelpulse\kernelpulse\config\settings.json` |
| Historique | `~/.local/share/kernelpulse/history.sqlite3` | `%APPDATA%\kernelpulse\kernelpulse\data\history.sqlite3` |

## Vie privée et sécurité

- **Local d'abord** : l'historique reste dans une base SQLite sur votre machine. KernelPulse n'a ni compte, ni télémétrie, ni service dans le nuage.
- **Rien n'est envoyé sans votre demande** : le seul usage du réseau est l'analyse IA facultative, que vous lancez vous-même après avoir relu le fichier.
- **Les secrets sont masqués** : les valeurs sensibles des lignes de commande et les noms d'utilisateur dans les chemins sont masqués avant tout appel IA et avant toute écriture en base. Les variables d'environnement ne sont jamais transmises.
- **Les clés d'API** sont stockées dans le trousseau du système, jamais dans un fichier, la base ou un journal.
- **Lien local** : l'interface parle au collecteur par un socket Unix sous Linux et un tube nommé restreint à votre utilisateur sous Windows, et vérifie que le programme derrière est bien le vrai collecteur.
- **Revue** : la revue de sécurité du lot 1 est dans [docs/security/2026-lot1.fr.md](docs/security/2026-lot1.fr.md) ; ses quatre constats importants ont depuis été corrigés. Pour signaler une vulnérabilité, voir [SECURITY.fr.md](SECURITY.fr.md).

KernelPulse est un outil de diagnostic, pas un produit de sécurité. Il ne rend jamais de verdict « sûr » ou « malveillant ».

## Analyse par IA (facultative)

L'analyse est facultative et jamais automatique. Dans les *Réglages*, choisissez un fournisseur :

| Fournisseur | Ce qu'il faut |
|---|---|
| **API Claude** (Anthropic) | Une clé d'API ; modèle `claude-opus-5-5` par défaut, modifiable |
| **API Gemini** (Google) | Une clé d'API ; modèle `gemini-2.5-pro` par défaut, modifiable |
| **Claude Code CLI** | La commande `claude` installée localement (aucune clé dans KernelPulse). Elle s'exécute avec tous les outils désactivés, depuis un dossier vide, le fichier lui étant fourni sur son entrée standard |

Fonctionnement :

1. Vous préparez un fichier de contexte : identité, ligne de commande avec secrets masqués, arbre de processus, historique et anomalies.
2. Vous le relisez. Puis vous cliquez sur « Envoyer ». Rien n'est envoyé avant.
3. Le fournisseur renvoie un diagnostic : identification, diagnostic, risques et actions recommandées.

Le masquage des secrets est fait au mieux : les valeurs comme `--password`, `TOKEN=`, les identifiants dans les URL, les longs jetons, `-H "Authorization: ..."`, `-u user:password` et `-p<motdepasse>` sont masquées, mais un secret sous une forme inhabituelle peut passer, donc relisez le fichier avant l'envoi. Les noms de processus, chemins et arguments sont traités comme des données non fiables : ils sont encadrés et échappés dans le fichier, jamais obéis, et aucun bouton d'action n'est construit à partir d'un rapport d'IA. Les variables `ANTHROPIC_API_KEY` et `GEMINI_API_KEY` ne servent que de repli en lecture seule quand aucune clé n'est stockée.

## FAQ

### Qu'est-ce que KernelPulse ?

KernelPulse est un moniteur de processus et gestionnaire de tâches gratuit et open source pour Windows et Linux, écrit en Rust avec egui. Il présente les programmes en cours en langage clair, garde un historique SQLite local et lève des alertes pour les applications nouvelles ou usurpées.

### KernelPulse est-il un antivirus ?

Non. KernelPulse ne détecte pas, ne bloque pas et ne supprime pas les logiciels malveillants, et il ne dit jamais qu'un programme est « sûr » ou « malveillant ». Il vous aide à comprendre ce qui s'exécute sur votre ordinateur. Gardez votre antivirus activé et analysez tout programme qui vous semble suspect.

### KernelPulse envoie-t-il mes données quelque part ?

Non, pas par défaut. L'historique reste dans une base SQLite locale, sans compte ni télémétrie. Le seul usage du réseau est l'analyse IA facultative, que vous lancez vous-même après avoir relu le fichier. Les secrets des lignes de commande sont masqués au mieux avant l'envoi.

### Quelle charge CPU et RAM ?

L'objectif est d'être aussi léger que possible, avec des budgets de CPU < 0,5 % et RSS < 25 Mo pour le collecteur, et CPU < 2 % et RSS < 80 Mo pour l'interface. **Le lot 1 ne tient pas encore ces budgets sous Linux.** Mesures sur un Intel Core i7-8665U pendant 600 secondes ([docs/perf/2026-lot1-linux.fr.md](docs/perf/2026-lot1-linux.fr.md)) :

| Programme | Mesuré | Budget |
|---|---|---|
| Collecteur, CPU (moyenne) | 1,85 % d'un cœur | < 0,5 % (non tenu) |
| Collecteur, RSS (pic) | 12,9 Mo | < 25 Mo (tenu) |
| Collecteur, écritures | 410 Mo/jour (délai d'écriture par défaut 5 min, session riche en événements ; voir ci-dessous) | < 520 Mo/jour (tenu, budget révisé) |
| Interface, CPU (moyenne) | 5,36 % | < 2 % (non tenu) |
| Interface, RSS (pic) | 115,2 Mo | < 80 Mo (non tenu) |

La ligne des écritures du collecteur vient d'une mesure ultérieure sur une base peuplée de 30 jours ([docs/perf/2026-lot1b-writes.fr.md](docs/perf/2026-lot1b-writes.fr.md)) : 586,7 Mo/jour dans la mesure du lot 1 (base vide), 961 Mo/jour sur base peuplée avant la révision du chemin d'écriture, **410 Mo/jour après** sur une session riche en événements et environ 215 Mo/jour sur une machine calme. Le budget avait d'abord été fixé à 50 Mo/jour ; 410 en étant huit fois plus, il a été **révisé à 520 Mo/jour** (la mesure plus 25 %, arrondie au-dessus). C'est plus de dix fois le premier budget : c'est une concession à ce que la conception écrit aujourd'hui, pas l'affirmation que le collecteur est léger pour le disque ; des économies supplémentaires sont possibles. Le préréglage 30 secondes écrit environ 2 Go/jour. La mémoire de l'interface a aussi augmenté régulièrement pendant la mesure. Windows n'a pas encore été mesuré. Il n'y aura pas de version publiée tant que les budgets ne sont pas tenus (voir [docs/RELEASE.fr.md](docs/RELEASE.fr.md)).

### Fonctionne-t-il sous Windows 11 et Ubuntu ?

Sous Ubuntu : oui. KernelPulse est développé et mesuré sur Ubuntu 26.04 (GNOME sous Wayland). Sous Windows 10/11 : le code compile et passe les contrôles locaux, mais la validation manuelle sur une vraie machine Windows reste à faire ; considérez donc la prise en charge de Windows comme non vérifiée. Les autres distributions Linux n'ont pas été testées.

### Existe-t-il un téléchargement ou un installateur ?

Pas encore. Aucun binaire n'est publié ; on compile depuis les sources avec `cargo build --release` (voir [Installation et compilation depuis les sources](#installation-et-compilation-depuis-les-sources)).

### Quels fournisseurs d'IA sont pris en charge ?

L'API Claude (Anthropic), l'API Gemini (Google) et la Claude Code CLI installée localement. L'analyse IA est facultative et KernelPulse s'utilise très bien sans elle.

### Quelle différence avec htop, btop ou le Gestionnaire des tâches ?

KernelPulse apporte une interface graphique sous Linux, un collecteur d'arrière-plan avec historique persistant, des noms d'applications en langage clair et des alertes pour les programmes nouveaux ou usurpés. Voir la [Comparaison](#comparaison) pour un tableau.

### Faut-il des droits d'administrateur ?

KernelPulse s'exécute avec votre utilisateur, et le démarrage automatique est par utilisateur, pas un service système. Certaines actions sur les processus d'autres utilisateurs ou la baisse d'une valeur `nice` demandent des droits élevés, comme avec tout gestionnaire de tâches.

## Feuille de route et état

KernelPulse est en **pré-version, lot 1**. Réalisé dans le lot 1 : collecteur et interface, historique SQLite avec rétention, onglet Diagnostic, modes Simple et Avancé, frise chronologique, alertes, notifications, fournisseurs d'IA et revue de sécurité.

Points ouverts avant une première version :

- Tenir les budgets de ressources sous Linux (CPU et écritures du collecteur, CPU et mémoire de l'interface).
- Valider et mesurer sur une vraie machine Windows ([liste de contrôle](docs/BUILD.fr.md)).
- Contrôles de sécurité propres à Windows (les quatre constats importants de la [revue de sécurité](docs/security/2026-lot1.fr.md) ont été corrigés après sa rédaction ; les chemins Windows ne sont que vérifiés à la compilation).
- Lot 2 : export de l'historique vers un outil centralisé.

Documents du projet : [fonctionnalités](docs/FEATURES.fr.md), [liste de publication](docs/RELEASE.fr.md), [guide de design](docs/DESIGN-GUIDE.fr.md), [stratégie qualité](docs/QUALITY-STRATEGY.fr.md).

## Contribuer

Les tickets et les pull requests sont les bienvenus. Il n'y a pas de CI : lancez les contrôles en local avant chaque commit :

```bash
cargo xtask check          # docs, fmt, clippy, contrôle Windows, tests, deny, audit, couverture
cargo xtask check --fast   # idem sans l'étape de couverture
```

Le code, les commentaires et les messages sont en anglais ; la documentation est bilingue (`nom.md` et `nom.fr.md`). Le développement se fait en TDD. Voir [docs/BUILD.fr.md](docs/BUILD.fr.md) et [docs/QUALITY-STRATEGY.fr.md](docs/QUALITY-STRATEGY.fr.md). Pour un problème de sécurité, n'ouvrez pas de ticket public : suivez [SECURITY.fr.md](SECURITY.fr.md).

## Licence

KernelPulse est distribué sous [licence Apache 2.0](LICENSE). Voir aussi [NOTICE](NOTICE).

<!--
Sujets GitHub suggérés (à définir dans les paramètres du dépôt par le mainteneur) :
process-monitor, task-manager, system-monitor, rust, egui, sqlite, windows, linux, htop-alternative,
process-explorer-alternative, diagnostics, performance-monitoring, ai-analysis, privacy, open-source
-->
