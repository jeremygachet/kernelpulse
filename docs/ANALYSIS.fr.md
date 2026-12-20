[English](ANALYSIS.md) | Français

# Analyse fonctionnelle — outils de suivi de processus

Objectif : retenir le meilleur de chaque outil existant pour construire un gestionnaire
de processus graphique, multiplateforme (Windows + Ubuntu), avec historique, détection
de programmes problématiques et analyse IA.

## 1. Panorama des outils

| Outil | Plateforme | Points forts à reprendre | Limites |
|---|---|---|---|
| **htop** | Linux/BSD/macOS | Jauges CPU par cœur, mémoire, swap ; tri par colonne ; vue arborescente ; filtre/recherche incrémentale ; envoi de signaux ; `nice` ; marquage multi-processus ; suivi d'un PID ; colonnes configurables | Aucun historique, pas de graphes, terminal uniquement |
| **btop / bpytop** | Linux/macOS/Win (partiel) | Graphes temps réel CPU / mémoire / réseau / disque, thèmes, très lisible | Pas d'historique persistant, pas d'analyse |
| **bottom (btm)** | Multi (Rust) | Rust + `sysinfo`, graphes par processus, regroupement par nom, widgets configurables | TUI, historique en mémoire seulement |
| **glances** | Multi | Seuils d'alerte (OK / CAREFUL / WARNING / CRITICAL), journal des alertes, export (InfluxDB, Prometheus), mode web | Lourd (Python), analyse sommaire |
| **atop** | Linux | **Journalisation continue sur disque + relecture** ("rejouer" l'état d'il y a 2 h), comptabilité des processus terminés, I/O disque par processus | Interface austère, Linux uniquement |
| **below** (Meta) | Linux | Enregistrement historique et navigation dans le temps, cgroups | Linux uniquement, orienté serveurs |
| **Process Explorer** (Sysinternals) | Windows | Arbre parent/enfant, handles & DLL ouvertes, vérification de signature, intégration **VirusTotal**, graphes par processus, "Find window's process" | Windows uniquement, pas d'historique |
| **System Informer** (ex-Process Hacker) | Windows | Services, connexions réseau par processus, GPU, priorités I/O, dumps mémoire | Windows uniquement |
| **Gestionnaire des tâches / Resource Monitor** | Windows | Historique d'applications (durée CPU cumulée), impact au démarrage, disque/réseau par processus, "processus ne répondant pas" | Peu de détails techniques |
| **GNOME System Monitor / KSysGuard** | Linux | Interface graphique simple, graphes historiques courts | Pas d'analyse |

## 2. Fonctionnalités retenues

### Socle (inspiré htop)
- Jauges : CPU global et **par cœur**, mémoire, swap, charge, uptime, nombre de tâches.
- Table des processus : PID, PPID, utilisateur, état, CPU %, mémoire (RSS/virtuelle), threads (Linux),
  lecture/écriture disque, durée d'exécution, commande.
- Tri par n'importe quelle colonne, **recherche/filtre** incrémental (nom, PID, commande).
- **Vue arborescente** parent/enfant (htop `F5`, Process Explorer).
- Actions : terminer (SIGTERM), tuer (SIGKILL), suspendre / reprendre (Unix), changer la priorité.
- Suivi d'un processus sélectionné (le panneau de détail reste accroché au PID).

### Visualisation (btop, bottom, Process Explorer)
- Graphes temps réel CPU / mémoire globaux.
- Graphes CPU / mémoire / I/O **par processus** dans le panneau de détail.

### Historique (atop, below, Gestionnaire des tâches)
- Tampon circulaire en mémoire (≈ 10 min à 1 s de résolution) pour les graphes.
- **Persistance SQLite** échantillonnée (toutes les 5 s) : système + top processus.
- Vue "Historique" : consommateurs cumulés, journal des processus apparus/terminés et courbes système
  sur une **période affichée** de 5 min, 1 h, 3 h, 1 jour, 3 jours, 14 jours ou 30 jours, commune à la
  ligne de temps du mode simple et à l'onglet Processus. Les données viennent de la source la plus fine
  qui couvre la période (mémoire, échantillons bruts, agrégats par minute ou par heure), 500 points par
  courbe au plus, en lecture seule et hors du fil de l'interface. Les programmes sont conservés moins
  longtemps que le système dans son ensemble : leurs courbes peuvent être plus courtes.
- Rétention configurable avec purge automatique.

### Détection de processus problématiques (glances, atop, Resource Monitor)
Règles heuristiques, chacune avec un niveau (Info / Attention / Critique) et une explication :
- **CPU soutenu** : > seuil pendant N secondes (boucle infinie, spin-lock).
- **Fuite mémoire probable** : croissance RSS monotone (pente de régression linéaire positive et
  corrélation forte) sur la fenêtre.
- **Mémoire excessive** : part de la RAM totale au-delà d'un seuil.
- **Zombie** / processus défunt non récolté par son parent.
- **Bloqué en I/O** : état `D` (uninterruptible sleep) persistant (Linux).
- **Tempête d'I/O disque** : débit lecture/écriture soutenu élevé.
- **Boucle de crash / redémarrage** : même exécutable relancé fréquemment avec de nouveaux PID.
- **Fork bomb / explosion d'enfants** : nombre d'enfants en forte hausse.
- Onglet "Problèmes" listant les anomalies actives + historique des anomalies en base.

### Analyse IA (nouveau)
- Un clic sur « Analyser {programme} » (menu contextuel, ou « Expliquer avec l'IA » dans la fiche d'application) : construit un dossier contexte (identité, commande
  **expurgée des secrets au mieux (relisez le dossier avant l'envoi)**, parent/enfants, statistiques historiques, anomalies détectées) et l'envoie
  au fournisseur choisi : API Claude (Anthropic, modèle `claude-opus-5-5` par défaut), API Gemini
  (Google) ou la CLI Claude Code locale.
- Réponse sous forme de fiche courte (en bref, ce que c'est, consommation, points d'attention, que faire,
  pour aller plus loin), puis **conversation** : 10 questions au plus par analyse, chacune renvoyée avec
  le dossier et les tours précédents ; jusqu'à 3 questions suggérées ne font que remplir le champ. Le
  contrat de fournisseur est `AiProvider::converse(system, dossier, tours)` (il a remplacé `analyze`).
  « Nouvelle analyse » abandonne une demande en cours : Claude Code est arrêté aussitôt, une requête
  d'API ne peut pas être interrompue et la prochaine analyse l'attend (10 min au plus pour Claude, 2 min
  pour Gemini).
- Jamais automatique : l'envoi est explicite, le contenu envoyé est visible avant l'envoi.
- Les clés d'API sont conservées dans le trousseau du système (les variables `ANTHROPIC_API_KEY` / `GEMINI_API_KEY`
  ne servent que de repli) ; architecture `AiProvider` extensible.

### Analyse locale et tâches de fond (lot 3)
Deux familles complémentaires, gardées séparées :
- **Calcul local** (statistiques sur l'historique de la machine, aucune dépendance nouvelle, rien ne sort du PC) : la **plage habituelle** de chaque programme (médiane et 95e centile des agrégats minute et heure, fiable à partir de 240 minutes d'historique ; lue dans des histogrammes dont les classes sont larges de 6 %, donc à 3 % près de la valeur exacte, et exacte pour une série qui ne change jamais ; les lignes d'agrégats n'existent que pour les plus gros consommateurs de chaque fenêtre, les 30 du processeur et les 30 de la mémoire par défaut (`persist_top_n`), si bien que les minutes d'un programme et le seuil de 240 minutes comptent les minutes où il en faisait partie : la plage décrit le programme quand il est parmi les plus gourmands), la **dérive lente de la mémoire** (tendance par moindres carrés, à partir de 3 jours), le **tri** qui abaisse une alerte de fuite mémoire ou de CPU soutenu d'Avertissement à Information quand le programme est dans sa plage habituelle (jamais Critique, Usurpation, NewApplication ni un autre type ; réglage `insights.triage`, toute la fonction `insights.enabled`, deux commutateurs de la carte Alertes de l'onglet Réglages) et les **incidents** (alertes du même programme ou parent espacées de moins de 10 minutes, « Par incident » dans Problèmes).
- **IA** (explique, conseille ; seulement sur un clic, sur un dossier que l'utilisateur a lu) : les sujets Process, Program, Alert et Machine ; « Expliquer cette alerte » (aussi quand le processus a disparu), « Faire le point » sur une période, un dossier complet par programme avec sa plage habituelle et sa tendance ; le dossier porte des résultats triés, pas des listes brutes. Effort par type (fiche medium, alerte low, point high, plafonné par le réglage de l'utilisateur) et modèle facultatif par type, montrés avant l'envoi.
- **Tâches de fond** (`core/jobs`) : une tâche lourde du collecteur est faite d'étapes courtes (50 ms au plus) avec un point de reprise, et l'onglet Diagnostic peut la suspendre, la reprendre ou l'annuler, pas la différer. La mise à jour horaire des plages habituelles en est une. L'hôte de tâches refuse `ScheduledAnalysis` : une analyse différée par « Envoyer plus tard » n'est pas une tâche du collecteur et n'est pas listée dans l'onglet Diagnostic ; l'interface la garde (`scheduled_analyses.json`) et la liste sur la page IA, avec ses propres déclencheurs (maintenant, quand inactif, à telle heure) et conditions (sur secteur seulement, inactif seulement). Elle garde son dossier, son fournisseur et son modèle figés, et ne part que tant que l'interface est ouverte, après un « L'envoyer maintenant ? » si elle a été manquée.
- **Deux copies des plages habituelles.** Le collecteur construit son jeu (première construction une minute après son démarrage, puis toutes les heures) et son analyseur le lit : **les alertes levées pendant la première minute après le démarrage n'ont pas de jeu et ne sont pas triées**. L'interface construit sa propre copie, sur un fil à elle, environ 20 s après le lancement puis toutes les heures, avec le même constructeur ; le jeu du collecteur n'est pas partagé par la liaison. Le constructeur de l'interface fait entre deux étapes une pause au moins quatre fois plus longue que son travail : il prend au plus un cinquième de cœur.
- Stockage : schéma v4 (`process_events.parent`), protocole 4. Mesuré sur une base synthétique de la taille de 5 jours d'historique : construction complète des plages ~50 ms (115 000 lignes, 288 programmes, étapes de 25 ms), mise à jour ~86 ms une fois par heure, dossier machine de 5 000 alertes ~13 ms. Le regroupement en incidents lit les 5 000 alertes les plus récentes de la période.
- Mémoire d'une construction : elle garde par programme trois histogrammes pondérés (processeur, mémoire, instances) et quelques compteurs, jamais les lignes. Sur le plus gros historique de la rétention Standard (14 jours de lignes minute et 90 jours de lignes heure, 322 560 + 86 400 lignes, build release, PC partagé) elle demande 250 à 380 ms de travail par étapes de 25 ms et retient environ 0,4 Mio (0,5 Mio mesurés avec le paquet en cours de lecture) ; garder un échantillon de 24 octets par ligne prenait 15 Mio pour à peu près le même temps.

## 3. Pistes ultérieures (roadmap)
- **Débit** réseau par processus et adresses distantes, fichiers / handles ouverts, modules chargés (Process Explorer). Le *nombre* de connexions par programme est fait.
- Vérification de signature + empreinte SHA-256 et réputation (VirusTotal).
- Services systemd / services Windows, programmes au démarrage.
- Mémoire vidéo par processus. (L'utilisation du GPU par processus est faite : compteurs « GPU Engine » sous Windows, `fdinfo` DRM sous Linux, en direct seulement.)
- Règles d'alerte personnalisées + notifications bureau.
- Export Prometheus / CSV, mode "relecture" temporelle façon atop.
- Mode TUI secondaire (ratatui) partageant le même cœur.
