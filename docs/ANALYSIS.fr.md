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
- Vue "Historique" : consommateurs cumulés sur 1 h / 24 h / 7 j, journal des processus apparus/terminés,
  courbes système sur la période.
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
- Bouton "Analyser avec l'IA" sur un processus : construit un dossier contexte (identité, commande
  **expurgée des secrets au mieux (relisez le dossier avant l'envoi)**, parent/enfants, statistiques historiques, anomalies détectées) et l'envoie
  au fournisseur choisi : API Claude (Anthropic, modèle `claude-opus-5-5` par défaut), API Gemini
  (Google) ou la CLI Claude Code locale.
- Réponse structurée : rôle probable du programme, diagnostic, risques (sécurité / stabilité),
  actions recommandées.
- Jamais automatique : l'envoi est explicite, le contenu envoyé est visible avant l'envoi.
- Les clés d'API sont conservées dans le trousseau du système (les variables `ANTHROPIC_API_KEY` / `GEMINI_API_KEY`
  ne servent que de repli) ; architecture `AiProvider` extensible.

## 3. Pistes ultérieures (roadmap)
- Connexions réseau par processus, fichiers / handles ouverts, modules chargés (Process Explorer).
- Vérification de signature + empreinte SHA-256 et réputation (VirusTotal).
- Services systemd / services Windows, programmes au démarrage.
- GPU par processus.
- Règles d'alerte personnalisées + notifications bureau.
- Export Prometheus / CSV, mode "relecture" temporelle façon atop.
- Mode TUI secondaire (ratatui) partageant le même cœur.
