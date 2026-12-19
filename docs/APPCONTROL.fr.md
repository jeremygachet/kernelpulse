[English](APPCONTROL.md) | Français

# AppControl → KernelPulse : comparaison et plan du mode simple

*Étude du 6 décembre 2026. Version anglaise : `APPCONTROL.md` (produite par la tâche T00b).*

**Contexte.** L'interface actuelle (façon htop) devient le **mode avancé**. Pour l'utilisateur courant,
KernelPulse aura un **mode simple** inspiré d'[AppControl](https://www.appcontrol.com/), gestionnaire de
tâches pour Windows 10/11 (AppControl Labs). On s'inspire des **fonctionnalités**, jamais de son nom,
de son apparence, de ses textes ni de sa base de descriptions : tout est conçu et rédigé par nous.

**Objectif « gratuit ».** Tout ce qui est prévu ici repose sur des API du système ou des bibliothèques
libres, sans service payant ni abonnement. L'historique n'est limité que par les réglages de rétention
de l'utilisateur (AppControl : 72 h en gratuit, 14 j à 49 $, 30 j à 89 $/an).

## AppControl en bref

| | |
|---|---|
| Plateformes | Windows 10/11 (et Windows Server) — **pas de Linux** |
| Modèle | Gratuit (72 h d'historique) ; Pro 49 $ une fois (14 j) ; Pro+ 89 $/an, 5 PC (30 j) |
| Idée centrale | Un « magnétoscope » des ressources : remonter le temps et voir quelle application a causé un pic |
| Points faibles relevés | ~150 Mo de RAM (contre ~61 Mo pour le Gestionnaire des tâches) ; historique enregistré seulement quand l'outil tourne ; pas de gestion des programmes au démarrage ; certaines règles restent techniques |

## Légende

**État dans KernelPulse :** ✅ déjà dans le prototype · 📋 déjà prévu (n° de tâche ou de fonctionnalité) · 🆕 nouveau, ajouté par cette étude.
**AppControl :** G = gratuit, P = Pro, P+ = Pro+.

## 1. Surveillance et historique

| Fonctionnalité AppControl | AC | KernelPulse | Comment le faire gratuitement (Linux / Windows) | Lot |
|---|---|---|---|---|
| CPU, mémoire, disque en direct | G | ✅ | sysinfo | — |
| GPU en direct (historique : non enregistré) | G | ✅ A8 (lot 2) | Windows : compteurs de performance « GPU Engine » lus par Perflib (par processus : le type de moteur le plus occupé ; rendu logiciel et NPU écartés) ; Linux : temps de moteur DRM par client dans `/proc/<pid>/fdinfo`, sinon `gpu_busy_percent` (total seulement) ; pas de NVML ; mémoire vidéo non faite | 2 |
| Réseau montant / descendant en direct et historique | G | 📋 A6 | sysinfo (interfaces) | 1 |
| Températures CPU / GPU, historique | G / P | 📋 A9 | Linux : hwmon via sysinfo ; Windows : WMI (couverture partielle, dépend du matériel) | 2 |
| Température des disques | P | 🆕 | Linux : hwmon `drivetemp` / SMART (lecture) ; Windows : WMI `MSFT_StorageReliabilityCounter` | 3 |
| Historique remontable dans le temps | G 72 h, P 14 j, P+ 30 j | ✅ + 📋 J (durée au choix, agrégation) | SQLite local | 1 |
| Historique même quand l'interface est fermée | ✗ (seulement si l'outil tourne) | 📋 E8 collecteur de session | — | 1 |
| Cliquer un point du graphe → voir les applications actives à cet instant | G | 🆕 M3 | requête sur les échantillons par processus | 1 |
| Survoler un pic → application responsable | G | 🆕 M3 | idem, infobulle | 1 |
| Sélection d'une plage à la souris pour zoomer | G | 🆕 M3 | egui_plot | 1 |
| Temps d'inactivité de l'utilisateur sur le graphe | G | 🆕 M3 | Windows `GetLastInputInfo` ; Linux D-Bus (moniteur d'inactivité GNOME / KDE, `logind IdleHint`) | 1 |
| Applications qui ont tourné puis se sont fermées | G | ✅ journal démarrages / arrêts | — | — |
| Épingler un instant avec une note | P+ | 🆕 M10 | table `pins` | 3 |
| Batterie et applications énergivores | P | 🆕 M8 | Linux `/sys/class/power_supply` + estimation par temps CPU ; Windows `GetSystemPowerStatus` + estimation | 2 |
| Jauges dans la zone de notification | P | 📋 H8 | crate `tray-icon` (optionnel, coût mesuré) | 3 |
| Widgets / écran externe | P+ | 🆕 | fenêtre compacte « toujours au-dessus » | 3 |
| Tableau de bord personnalisable | G / P | 🆕 M11 | panneaux déplaçables egui | 3 |
| Outil en ligne de commande (vue façon top + journal des démarrages) | ? | 📋 H10 (TUI) | lecture de la base / IPC | 3 |

## 2. Identification des applications

| Fonctionnalité AppControl | AC | KernelPulse | Comment le faire gratuitement | Lot |
|---|---|---|---|---|
| Description en langage simple de chaque processus | G (base propriétaire en ligne) | 🆕 M2 | 1) métadonnées locales : Windows `FileDescription` / `CompanyName` de l'exécutable ; Linux : fichier `.desktop` (nom, commentaire) et description du paquet (`dpkg`) ; 2) **base ouverte de processus courants rédigée par nous** (JSON embarqué, FR/EN, contributions possibles) ; 3) bouton « Expliquer avec l'IA » (déjà ✅) | 1 |
| Nom convivial + icône de l'application | G | 🆕 M2 | Windows : icône de l'exécutable (`SHGetFileInfo`) ; Linux : icône du thème via le `.desktop` ; cache local | 1 |
| Éditeur, signature « Vérifié / Non signé » | G | 📋 D9 | Windows : Authenticode (`WinVerifyTrust`) ; Linux : appartenance à un paquet installé + vérification `dpkg --verify` | 1 (avancé de lot 2) |
| Fiche fichier : version, dates, chemin, empreinte, propriétaire | G | ✅ partiel + 📋 D8 | SHA-256 calculé à la demande | 1 |
| Signalement des applications suspectes | G (base en ligne) | 📋 F12 | règles locales : non signé, lancé depuis un dossier temporaire, nom imitant un binaire système, exécutable supprimé du disque | 2 |
| Explication des processus système (vmmem, etc.) | G | 🆕 M2 | base ouverte (ci-dessus) | 1 |
| Services Windows | G | 📋 D7 | Windows SCM ; Linux unités systemd | 2 |
| Tri par éditeur, type d'application | G | 🆕 M1 | — | 1 |

## 3. Actions sur les applications

| Fonctionnalité AppControl | AC | KernelPulse | Comment le faire gratuitement | Lot |
|---|---|---|---|---|
| Fermer / tuer | G | ✅ + 📋 T22b (arbre, toutes les instances, tests) | — | 1 |
| Désactiver une application (empêcher son lancement) | G | 🆕 M5 | règle « fermer dès le lancement » appliquée par le collecteur (sans droits admin pour ses propres processus) ; option Windows via stratégie système plus tard | 2 |
| Bloquer un éditeur entier | G | 🆕 M5 | même règle, sur l'éditeur signé | 2 |
| Règles personnalisées | G | 📋 F16 | moteur de règles du collecteur | 2 |
| Priorité retenue entre deux lancements | P | 🆕 M6 | le collecteur réapplique la priorité au démarrage du programme | 2 |
| Pare-feu par application / éditeur | P | 🆕 M7 | Windows : règles du Pare-feu Windows (API COM, droits admin) ; Linux : nftables par cgroup ou intégration d'OpenSnitch (libre) — plus complexe | 3 |
| Liste blanche des alertes | P | 📋 T19 | — | 1 |
| Mode pause de la surveillance | P | ✅ (interface) ; 🆕 pause du collecteur | — | 1 |
| Processus système protégés (ce qu'on peut tuer ou non) | G | 🆕 dans T22b | liste des processus critiques ; fermeture seulement après saisie du nom exact, jamais proposée depuis un rapport IA | 1 |

## 4. Alertes et confidentialité

| Fonctionnalité AppControl | AC | KernelPulse | Comment le faire gratuitement | Lot |
|---|---|---|---|---|
| Alerte « nouvelle application jamais vue » (surtout non signée) | G | 🆕 M4 | table des exécutables connus (chemin + empreinte) ; première apparition → notification | 1 |
| Accès caméra / micro / localisation par application | G | 🟡 M9 (lot 2) | Windows : registre `CapabilityAccessManager\ConsentStore`, utilisateur et machine, en lecture seule, sans droits admin, toutes les 10 s au plus (quelques applications intégrées ou du Store ne peuvent pas être rapprochées : « Limitée » en permanence) ; Linux : vu tant que cela dure par les périphériques vidéo et audio ouverts (derrière un serveur de son, c'est le serveur qui est montré), retenu 24 h en mémoire ; localisation non mesurée sous Linux ; code Linux pas encore compilé ni exécuté | 2 |
| Connexions réseau par application | G | 🟡 D3 (lot 2) | le **nombre** de connexions TCP établies et de points d'écoute UDP ouverts par programme, toutes les 5 s au plus, aucune adresse conservée ; Windows : tables de l'IP helper (famille `GetExtendedTcpTable` / `GetExtendedUdpTable`) ; Linux : sans droits d'administrateur, les programmes des autres utilisateurs ne peuvent pas être lus ; pas de débit par programme | 2 |
| Alerte « première connexion d'une application » | P | 🆕 M9 | à partir des connexions | 2 |
| Alerte programme ajouté au démarrage | P | 🆕 M9 | surveiller les emplacements de démarrage : Windows clés `Run`, dossier Démarrage, tâches planifiées, services ; Linux `~/.config/autostart`, `/etc/xdg/autostart`, unités systemd utilisateur, crontab | 2 |
| **Gérer** les programmes au démarrage (activer / désactiver) | ✗ | 🆕 M9 | mêmes emplacements, modifications réversibles | 2 |
| Alerte modification du fichier `hosts` | P | 🆕 M9 | empreinte du fichier toutes les minutes | 2 |
| Alerte température critique | P | 🆕 M8 | seuil réglable | 2 |
| Alertes de forte consommation | — | ✅ 8 règles + 📋 F11 notifications | — | 1 |
| Position des notifications | G | 📋 T20 | — | 1 |
| Alerte bureau à distance, extension de navigateur | P+ | — | hors périmètre pour l'instant | — |

## 5. Interface, IA et multi-PC

| Fonctionnalité AppControl | AC | KernelPulse | Comment le faire gratuitement | Lot |
|---|---|---|---|---|
| Vue simple orientée « applications » | G | 🆕 M1 | voir section 6 | 1 |
| Thème clair / sombre suivant le système | G | 📋 H7 | egui (thème du système) | 1 |
| Raccourci global pour ouvrir l'outil | G | 🆕 M12 | crate `global-hotkey` (Ctrl+Maj+Échap déjà pris : proposer Ctrl+Alt+K) | 3 |
| Langues multiples | G | 📋 T02b (FR / EN) | — | 1 |
| Interroger l'historique avec son propre assistant IA (MCP, lecture seule) | G (1 PC), P+ (multi-PC) | 🆕 M13 | serveur MCP local en lecture seule, désactivé par défaut ; fonctionne avec Claude Code (déjà prévu comme fournisseur) | 3 |
| Analyse IA d'un processus intégrée | ✗ (« apportez votre IA ») | ✅ + 📋 G0 (Claude, Gemini, Claude Code) | — | 1 |
| Plusieurs PC, alertes centralisées | P+ | 📋 J8 export centralisé | — | 2 |
| Linux | ✗ | ✅ | — | — |
| Légèreté | ~150 Mo | 📋 budgets L (< 25 Mo collecteur, < 80 Mo interface) | — | 1 |

## 6. Mode simple — conception

Bascule **Simple / Avancé** dans la barre du haut (mémorisée). Le mode simple est l'écran d'accueil par
défaut ; le mode avancé est l'interface actuelle (jauges par cœur, table htop, arbre, signaux).

1. **Ligne de temps** en haut (M3) : courbes CPU / mémoire / disque sur la période choisie
   (5 min, 1 h, 3 h, 1 jour, 3 jours, 14 jours ou 30 jours : la période affichée, construite au lot 2), (le panneau réseau reste vide et les bandes d'inactivité ne sont pas encore tracées) ; survol d'un pic → « causé par Firefox (62 %) » ;
   clic → la liste dessous montre les applications de cet instant ; glisser pour zoomer.
2. **Liste des applications** (M1) : une ligne par application (pas par processus), avec icône, nom
   convivial, éditeur et badge « Vérifié / Non signé », impact (Faible / Moyen / Élevé) au lieu de
   pourcentages bruts, description en une phrase (M2). Tri par impact, nom, éditeur.
3. **Fiche application** au clic : description, éditeur, emplacement, historique de consommation,
   alertes passées, accès caméra / micro (lot 2), connexions (lot 2), et trois gros boutons :
   **Fermer**, **Désactiver** (lot 2), **Expliquer avec l'IA**.
4. **Fil d'alertes** (M4) : nouvelles applications, anomalies, accès sensibles, en langage simple,
   chacune avec « Ignorer à l'avenir ».

## 7. Synthèse

- **Déjà présent ou prévu :** surveillance en direct, historique (plus long qu'AppControl), journal des
  applications fermées, fermeture, liste blanche, notifications, IA intégrée, multi-PC via l'export.
- **Nouveau, ajouté au lot 1 :** mode simple (M1), identification conviviale des applications (M2),
  ligne de temps interactive (M3), alerte nouvelle application (M4), signature avancée du lot 2 au lot 1.
- **Nouveau, lot 2 :** désactiver / bloquer une application ou un éditeur (M5), priorité retenue (M6),
  batterie et températures (M8), confidentialité et démarrage : caméra, micro, localisation, connexions,
  programmes au démarrage, fichier `hosts` (M9).
- **Nouveau, lot 3 :** pare-feu par application (M7), épingles sur la ligne de temps (M10), tableau de
  bord personnalisable (M11), raccourci global (M12), serveur MCP en lecture seule (M13).
- **Avantages de KernelPulse :** Linux et Windows, entièrement gratuit, historique sans limite imposée,
  collecte même interface fermée, IA intégrée au choix (Claude, Gemini, Claude Code), plus léger.

## Sources

- [AppControl — site officiel](https://www.appcontrol.com/), [tarifs](https://www.appcontrol.com/pricing/), [journal des versions](https://www.appcontrol.com/changelog/)
- [Pureinfotech — AppControl, alternative au Gestionnaire des tâches](https://pureinfotech.com/appcontrol-windows-11-task-manager-alternative/)
- [Hardware Busters — AppControl turns Task Manager into a time machine](https://hwbusters.com/news/appcontrol-turns-task-manager-into-a-time-machine/)
- [AlternativeTo — AppControl](https://alternativeto.net/software/appcontrol--power-up-your-task-manager/about)
- Non lus (accès refusé) : [Windows Report](https://windowsreport.com/appcontrol-review/), [The Windows Club](https://www.thewindowsclub.com/appcontrol-task-manager-for-pc), [TechPP](https://techpp.com/2026/03/24/appcontrol-task-manager-alternative/)
