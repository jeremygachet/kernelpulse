# Mesures d'écriture du lot 1b (3 préréglages, base peuplée), Linux

Deux mesures sur la même machine, avec la même méthode, avant et après la révision du chemin d'écriture (W7). **Mesure 1 (avant W7)** : le budget d'écriture de 50 Mo/jour était dépassé d'un facteur 20. **Mesure 2 (après W7)** : environ 410 Mo/jour au préréglage par défaut sur une session riche en événements, environ 215 Mo/jour sur une machine calme. Le budget de 50 Mo/jour n'est toujours pas tenu, d'un facteur 8 (riche en événements) à 4 (calme). Le propriétaire du projet a donc décidé de **réviser le budget à partir de la mesure** (règle : mesure au préréglage par défaut + 25 %, arrondie au multiple de 10 Mo supérieur) : **520 Mo/jour** pour le préréglage par défaut, sur la session riche en événements. C'est plus de 10 fois les 50 Mo/jour d'origine ; les documents le disent.

Résumé des chiffres (Mo/jour, régime établi, session riche en événements, préréglage par défaut en gras) :

| Préréglage | Avant W7 (mesure 1) | Après W7 (mesure 2) | Machine calme, après W7 |
|---|---|---|---|
| Fréquent, 30 s | 2 415 | 1 985 | 1 409 |
| **Équilibré, 5 min (défaut)** | **961** | **410** | **216** |
| Économe, 15 min | 783 | 358 | 157 |

## Mesure 2 (après W7), méthode et conditions

- Machine : Intel Core i7-8665U (4 cœurs / 8 threads), 31 Go de RAM, Ubuntu, noyau 7.0.0-48, profil release de Rust. Branche `lot1b-W6-write-measurements` = `lot1` à `f86cb5a` (écritures par lots W4, IPC W5 et schéma d'écriture W7 fusionnés).
- Même base de départ peuplée que la mesure 1 (environ 30 jours de données synthétiques, 93 Mo ; schéma désormais v3 puisque la base de départ est créée par le nouveau collecteur), copiée pour chaque exécution. Mêmes dossiers jetables de données, de configuration et de `XDG_RUNTIME_DIR` ; les vraies données et les vrais réglages n'ont jamais été touchés.
- **Changement d'outil, imposé** : `cargo xtask bench --target collector` fabrique désormais sa propre configuration jetable (visite déjà faite) et remplace `KERNELPULSE_CONFIG_DIR` : il ne peut plus porter le délai d'écriture. La mesure 2 lance donc le collecteur directement, avec `timeout -s TERM <secondes>`, et lit `write_bytes` de `/proc/<pid>/io` toutes les 0,2 s (l'échantillonneur de la mesure 1, qui concordait avec le banc à 5 % près). `xtask` n'a pas été modifié. Le CPU et le RSS ne sont pas mesurés cette fois.
- Durées : 900 s à 30 s (30 écritures), 4 000 s à 5 min (14 écritures) et à 15 min (5 écritures). 4 000 s couvrent aussi la première maintenance **horaire** (la nouvelle cadence, `max(1 h, délai)`) de chaque exécution. Au moins trois écritures par préréglage dans tous les cas. L'écriture d'arrêt a lieu après que l'échantillonneur a perdu le processus : elle **n'est pas comptée** (c'est une écriture du tampon de plus, de la taille d'une écriture à chaud).
- **Deux situations de charge**, sur la même machine, en deux séries successives (les trois préréglages d'une série ont tourné en parallèle, un collecteur chacun, dossiers séparés) :
  - **Riche en événements (« chargée »)** : reproduit la mesure 1. Un générateur jetable lance environ 1,2 processus éphémère par seconde (100 noms distincts, ligne de commande d'environ 650 octets, durée de vie 12 s). Résultat : environ 819 événements et 4,2 lignes tamponnées par seconde, soit environ 1 290 lignes par 5 minutes, contre 710 événements et 3,96 lignes/s dans la mesure 1.
  - **Calme** : pas de générateur. Environ 130 événements par 5 minutes (l'activité de fond de la machine), 1,95 ligne/s, environ 590 lignes par 5 minutes.
- **Laquelle sert au budget, et pourquoi** : la situation **riche en événements**. Elle reproduit la charge de la mesure qui avait échoué (comparaison avant/après à charge égale), c'est le cas pessimiste, et un budget tenu dans ce cas l'est aussi sur une machine calme (qui écrit environ moitié moins). Les chiffres calmes sont donnés comme cas typique au repos ; ils ne fixent pas le budget.
- **Charge** : 0,5 à 0,7 au départ de chaque série (sous la règle de 1,5), 0,2 à 0,4 à la fin. La concurrence n'a pas fait dépasser la règle, les préréglages ont donc tourné en parallèle. Les octets écrits ne dépendent de toute façon pas de la charge CPU.
- Outils (jetables, hors dépôt, conservés avec le rapport de mesure) : `populate.py` (base de départ), `gen.py` (événements), `sampler.py` (échantillonneur d'E/S), `run2.sh`, `analyze3.py`.
- Les données sont synthétiques (noms aléatoires dans un lot de 160) ; les événements générés sont de courts processus Python ; les chiffres sont ceux de cette machine.

### Construction des chiffres

`write_bytes` compte les octets que le processus a salis (pages de 4 Kio ; WAL et point de contrôle vers le fichier principal compris). Comme dans la mesure 1, les octets sont attribués par fenêtre de temps : une écriture du tampon est la seconde du journal de -0,7 s à +1,7 s autour de sa ligne (« history write: N rows in 1 transaction »). La maintenance n'a pas de ligne de journal et s'exécute à un point d'écriture : ses octets sont donc dans les fenêtres d'écriture, et elle est mesurée **par différence** avec les écritures à chaud de la même exécution, sur l'écriture qui l'a portée et la suivante (le point de contrôle des pages de la maintenance a lieu à l'écriture suivante).

- **Par écriture (à chaud)** : moyenne des écritures hors maintenance après les 25 premières minutes (les premières minutes sont plus lourdes : cache froid, premier point de contrôle de la base de départ). 7 écritures à 5 min, 2 à 15 min, 16 à 30 s (à partir de 400 s).
- **Vidages par jour** = octets par écriture x écritures par jour (86 400 / délai).
- **Maintenance par exécution** = excédent de l'exécution horaire sur la base à chaud, mesuré une fois par situation au préréglage 5 min (14 écritures, exécution à 3 660 s) : 3,2 Mo calme, 3,5 Mo riche en événements. Appliqué à tous les préréglages (la maintenance ne dépend du délai que par sa cadence ; à 15 min, l'exécution n'a été vue que dans sa première moitié, environ 1,0 Mo, avant l'arrêt du processus). La première maintenance de chaque exécution, 60 s après le démarrage, est une maintenance de démarrage sur la base de départ (1,1 Mo calme, 3,0 Mo riche en événements avec son point de contrôle) et n'est pas un chiffre de régime établi. **24 exécutions par jour** à tous les préréglages (cadence horaire).
- **Autres** (tout ce qui est hors des fenêtres d'écriture : inventaire des exécutables, socket, fichier de journal) : 1 à 4 Mo/jour, et non plus les 4 Kio toutes les 10 s de la mesure 1 (c'était le transitoire de calcul des empreintes, que W7 a supprimé).

### Résultats, session riche en événements (fixe le budget)

| Préréglage | Écriture à chaud | Lignes par écriture | Écritures / jour | Vidages Mo/jour | Maintenance Mo/jour (24 x 3,5) | Autres | **Total Mo/jour** | Extrapolation brute de la fenêtre |
|---|---|---|---|---|---|---|---|---|
| Fréquent, 30 s | 643 Kio | 130 | 2 880 | 1 896 | 85 | 4 | **1 985** | 2 361 |
| **Équilibré, 5 min** | **1 097 Kio** | **1 286** | **288** | **323** | **85** | **2** | **410** | **553** |
| Économe, 15 min | 2 748 Kio | 3 863 | 96 | 270 | 85 | 3 | **358** | 391 |

### Résultats, machine calme

| Préréglage | Écriture à chaud | Lignes par écriture | Écritures / jour | Vidages Mo/jour | Maintenance Mo/jour (24 x 3,2) | Autres | **Total Mo/jour** | Extrapolation brute de la fenêtre |
|---|---|---|---|---|---|---|---|---|
| Fréquent, 30 s | 450 Kio | 60 | 2 880 | 1 329 | 79 | 1 | **1 409** | 1 401 |
| **Équilibré, 5 min** | **457 Kio** | **587** | **288** | **135** | **79** | **2** | **216** | **265** |
| Économe, 15 min | 764 Kio | 1 764 | 96 | 75 | 79 | 3 | **157** | 134 |

« Extrapolation brute de la fenêtre » = total des octets écrits dans la fenêtre ramené à un jour (la méthode de `xtask bench`). Elle inclut les transitoires de démarrage et une seule maintenance horaire en 4 000 s : elle n'est donc pas retenue comme résultat ; elle est donnée pour comparer à la mesure 1, qui l'utilisait.

### Transactions par jour

Une transaction par écriture du tampon : 2 880 (30 s), 288 (5 min), 96 (15 min). Les écritures d'empreintes et la maintenance ont leurs propres transactions, non comptées (environ 24 exécutions de maintenance par jour).

### Ce qui change par rapport à la mesure 1, par source (riche en événements, préréglage par défaut)

| Source | Avant (Mo/jour) | Après (Mo/jour) | Pourquoi |
|---|---|---|---|
| Écritures du tampon | 882 (environ 330 écritures de 2,4 Mo, 3 sur 5 déclenchées par le plafond de 1 Mio) | 323 (288 écritures de 1,1 Mo, toutes par le délai) | index sur le nom supprimé, plafond relevé à 6 Mio |
| Maintenance | environ 150 (144 exécutions d'environ 1,0 Mo, une observation) | 85 (24 exécutions de 3,5 Mo) | cadence horaire ; chaque exécution est plus lourde que l'ancienne toutes les 10 min (plus de données à agréger par exécution) |
| Autres (`known_executables`) | 126 | 2 | empreintes écrites avec le vidage, rien d'écrit en régime établi |
| **Total** | **1 008 (échantillonneur), 961 (banc)** | **410** | |

La maintenance pèse désormais 21 % du total, et le vidage 79 %. Le volume du vidage vient surtout des événements : 830 des 1 290 lignes d'une écriture de 5 minutes.

### Taille mesurée d'une écriture, et estimation

`estimate_write_bytes_per_day` (retention.rs) a été recalibrée sur ces chiffres : partie fixe par écriture 150 pages (environ 615 Ko : pages feuilles de tables et d'index touchées, trames WAL, point de contrôle), 400 octets par ligne tamponnée, 3,5 Mo par maintenance horaire, 1,43 ligne de processus par emplacement `top_n` et 239 000 lignes d'événements par jour (la session riche en événements). Elle donne 2 002, 409 et 291 Mo/jour à 30 s, 5 min et 15 min, contre 1 985, 410 et 358 mesurés ; le test `estimate_matches_measurement_within_30_percent` la garde à moins de 30 % des chiffres de ce document. L'estimation affichée dans l'interface est donc celle d'une session riche en événements ; une machine calme écrit environ moitié moins.

## Limites de la mesure 2

- Une machine, une exécution par préréglage et par situation, trois collecteurs concurrents sur le même disque (les octets n'en dépendent pas), une base synthétique, un générateur d'événements synthétique.
- Des fenêtres de 15 et 67 minutes extrapolées à un jour. Les chiffres à chaud sont des moyennes de 2 à 16 écritures avec une dispersion de ±20 % et une lente dérive à la baisse pendant la première heure : le vrai régime établi peut être un peu plus bas. Le chiffre à 15 minutes repose sur deux écritures à chaud.
- La maintenance est vue une fois par situation (à 5 min) et appliquée aux autres préréglages ; l'exécution à 15 min n'a montré que sa première moitié. Le coût d'une maintenance dépend de la quantité de données à agréger et à purger (riche en événements : 3,5 Mo, calme : 3,2 Mo).
- L'écriture d'arrêt et les premières minutes ne sont pas dans les chiffres.
- Le préréglage 30 s écrit toujours environ 2 Go/jour : avec un petit lot toutes les 30 s, la partie fixe d'une écriture (environ 600 Ko) domine. Ce n'est pas un préréglage pour une machine soucieuse de ses écritures ; son coût est affiché dans l'interface.
- `write_bytes` est le décompte du noyau côté disque (granularité de page, point de contrôle compris). Les appels `write` du collecteur lui-même sont environ 1,3 fois plus petits (880 Kio contre 1 097 Kio par écriture à 5 min, riche en événements).
- Pas d'exécution d'une journée entière ; pas de mesure Windows (T26) ; CPU et RSS non mesurés.

## Mesure 1 (avant W7), conservée telle que mesurée

Le texte ci-dessous est la première mesure, inchangée hormis ses niveaux de titre. Elle a arrêté le travail sur le budget d'origine ; la révision du budget de cette tâche remplace cet arrêt.


Mesure seule : aucun code, budget ou seuil n'a été modifié pour obtenir ces chiffres. Verdict : **le budget d'écriture (< 50 Mo/jour) n'est tenu à aucun des trois préréglages de délai d'écriture sur une base peuplée**, préréglage par défaut (Équilibré, 5 min) compris. Mesuré : environ 1 000 Mo/jour à 5 min, soit 20 fois le budget. Le recalibrage de `estimate_write_bytes_per_day` n'a donc pas été fait (voir « Statut »).

### Machine et conditions

- Intel Core i7-8665U (4 cœurs / 8 threads), 31 Go de RAM, Ubuntu, noyau 7.0.0-48. Profil release de Rust. Branche `lot1` à `daa2853` (écritures par lots W4 et IPC W5 fusionnées).
- Chaque exécution a utilisé un dossier de données jetable, un dossier de configuration jetable ne contenant que `{"flush_interval_secs": N}` et un `XDG_RUNTIME_DIR` jetable (le verrou d'instance et le socket IPC ne rencontrent donc pas le collecteur que l'utilisateur fait déjà tourner). Les vraies données et les vrais réglages n'ont jamais été touchés.
- **Charge : règle non respectée.** La charge à 1 minute valait 1,24 au départ des trois exécutions (sous la règle de 1,5) mais est montée à 4-16 pendant (autre activité de la machine, plus la maintenance des trois collecteurs). Les octets écrits ne dépendent pas de la charge CPU ; les chiffres de CPU et de RSS affichés par le banc **ne sont pas** valides et ne sont pas donnés comme résultats.
- Les trois exécutions ont tourné **en parallèle** (un collecteur par préréglage, dossiers séparés) pour tenir en une heure. Elles ne partagent aucun fichier ; elles partagent le disque et le processeur.
- Les fenêtres du banc ont duré plus longtemps que demandé en temps réel (échantillonnage ralenti par la charge) : 805 s, 2 413 s et 3 590 s de vie du collecteur au lieu de 600, 1 800 et 2 700 s. Les chiffres ci-dessous utilisent la vraie fenêtre.

### Méthode (reproductible)

1. Compiler : `cargo build --release -p kernelpulse-collector`.
2. Amorce : lancer une fois le collecteur sur un dossier de données jetable vide (il crée le schéma), l'arrêter par SIGTERM.
3. Peupler (script jetable, hors dépôt ; texte conservé avec le rapport de mesure) : remplit l'amorce avec environ 30 jours de données synthétiques calquées sur la rétention Standard : 8 640 lignes système brutes (24 h à 10 s), 21 600 lignes processus brutes (6 h, 30 lignes par fenêtre de 30 s, 160 noms distincts), 43 200 lignes système à la minute (30 j), 720 à l'heure, 604 800 lignes processus à la minute (14 j x 30 noms), 43 200 à l'heure (30 j x 60 noms), 3 000 événements, 3 000 anomalies, et les 89 exécutables des processus en cours dans `known_executables` avec taille, date et SHA-256 réels, plus `meta.baseline_done` (le collecteur se comporte comme sur une installation établie). Résultat : une base de 93 Mo. La même amorce est copiée pour chaque exécution.
4. Exécuter, une par préréglage, le préréglage étant dans le `settings.json` du dossier de configuration jetable :
   `KERNELPULSE_DATA_DIR=<d> KERNELPULSE_CONFIG_DIR=<c> XDG_RUNTIME_DIR=<r> cargo xtask bench --target collector --binary target/release/kernelpulse-collector --secs <S> --no-gate`
   avec S = 600 (30 s), 1 800 (5 min), 2 700 (15 min), et, à côté, un échantillonneur lisant `write_bytes` de `/proc/<pid>/io` toutes les 0,2 s. `xtask bench` n'a pas été modifié.
5. Analyse : le collecteur écrit une ligne de journal par écriture (« history write: N rows in 1 transaction (raison) »). Une fenêtre d'écriture va de la seconde du journal -0,7 s à +1,7 s ; les octets qu'elle contient sont les « écritures du tampon » (la maintenance d'un cycle tourne juste après l'écriture, dans la même fenêtre : on ne peut pas la séparer par le temps) ; les octets hors fenêtre sont « autres ».

`write_bytes` compte les octets que le processus a salis (granularité de page, 4 Kio), WAL et point de contrôle vers le fichier principal compris. Une page salie deux fois avant d'atteindre le disque compte une fois.

### Résultats

| Préréglage | Fenêtre | `xtask bench` (Mo/jour) | Échantillonneur, total (Mo/jour) | Écritures du tampon | Autres | Budget |
|---|---|---|---|---|---|---|
| Fréquent, 30 s | 805 s | 2 414,6 | 2 531 | 26 écritures, 22,3 Mo (2 394 Mo/jour) | 1,3 Mo (138 Mo/jour) | < 50 : **non tenu** |
| **Équilibré, 5 min (défaut)** | 2 413 s | 961,4 | 1 008 | 10 écritures, 24,6 Mo (882 Mo/jour) | 3,5 Mo (126 Mo/jour) | < 50 : **non tenu** |
| Économe, 15 min | 3 590 s | 782,7 | 821 | 11 écritures, 28,9 Mo (694 Mo/jour) | 5,3 Mo (126 Mo/jour) | < 50 : **non tenu** |

Référence : T25 avait mesuré 586,7 Mo/jour sur base **vide** avec une écriture par cycle. Sur la base peuplée, le tampon ne ramène les écritures que de 2,5 Go/jour (30 s) à environ 0,8 à 1 Go/jour (5 et 15 min) ; on reste très loin du budget.

`xtask bench` extrapole à partir des horodatages des échantillons après le premier ; l'échantillonneur à partir de toute la vie du processus après la première seconde. Les deux concordent à 5 % près.

### Ventilation par source

- **Écritures du tampon** (une transaction chacune, « 1 transaction » sur chaque ligne du journal ; l'écriture d'arrêt n'est pas comptée) :
  - préréglage 30 s : 88 Kio (la première, presque vide), puis 0,4 à 2,9 Mo, **environ 0,4 Mo (330 à 440 Kio) une fois chaud** (après environ 10 min), pour 97 à 163 lignes par écriture. 2 880 écritures par jour.
  - préréglage 5 min : 1,0 à 4,2 Mo par écriture, médiane 1,9 Mo, moyenne 2,4 Mo, 918 à 1 216 lignes. Trois écritures sur cinq sont déclenchées par le **plafond du tampon** (80 % de 1 Mio), pas par le délai : le tampon se remplit en environ 4 minutes (environ 3,7 lignes par seconde), le délai effectif est donc d'environ 260 s, soit environ 330 écritures par jour.
  - préréglage 15 min : 1,7 à 3,8 Mo par écriture, médiane 2,7 Mo, moyenne 2,6 Mo, 914 à 2 289 lignes. **Toutes les écritures après la première sont déclenchées par le plafond du tampon** : le délai de 15 min n'est jamais atteint ; environ 260 écritures par jour (11 en 3 590 s).
  - Une écriture d'environ 1 000 lignes coûte 2 à 3 Mo, soit 2 à 3 Kio par ligne pour 60 à 120 octets utiles. Causes probables (non isolées ici, pas d'instrumentation par table) : les trois index de `process_samples` (une page au hasard de `idx_proc_name` par ligne), et chaque page salie comptée pour le WAL puis à nouveau pour le point de contrôle.
- **Maintenance** : tourne dans le même cycle qu'une écriture, ses octets sont donc dans les fenêtres d'écriture. Par différence à 30 s : l'écriture portant la maintenance à 665,8 s a coûté 1 464 Kio contre environ 380 Kio pour ses voisines, soit **environ 1,0 Mo par maintenance** (la première, à 60 s, a coûté 1 632 Kio). Ramené à 144 exécutions par jour : **environ 150 Mo/jour à elle seule**, soit trois fois le budget. Cette estimation repose sur une seule observation nette : c'est un ordre de grandeur.
- **Autres écritures** (hors fenêtres d'écriture) : 4 Kio réguliers toutes les 10 s (une page par tick, la période de `HASH_INTERVAL_SECS`) plus quelques salves de 16 à 44 Kio. Environ **126 à 138 Mo/jour**, identiques aux trois préréglages, comme attendu pour un coût indépendant du délai d'écriture. Attribuées aux écritures de `known_executables` par la période et la taille ; **déduit, non instrumenté**.

### Transactions par jour

D'après le journal du collecteur, une transaction par écriture du tampon : environ 2 880 (30 s), 330 (5 min), 260 (15 min). Les transactions de la maintenance et de `known_executables` ne sont pas journalisées et ne sont pas comptées ici.

### Limites

- Une machine, une exécution par préréglage, exécutions simultanées, charge supérieure à 1,5 pendant les exécutions (les octets ne dépendent pas de la charge, mais un nouveau passage séquentiel propre n'a pas été fait).
- La base est synthétique (noms tirés d'un lot de 160, valeurs aléatoires) : la dispersion des pages d'index peut différer d'un vrai historique. Une vraie base de 86 Mo existe sur cette machine et n'a volontairement pas été utilisée.
- Des fenêtres de 13 à 60 minutes extrapolées à la journée : les premières minutes sont plus lourdes (cache froid, première maintenance). Le chiffre à 30 s contient environ 10 min de mise en route sur 13 min : il surestime le chiffre « chaud » jusqu'à environ 2 fois (chaud : environ 0,4 Mo x 2 880 = 1,1 Go/jour, plus 0,15, plus 0,13, soit encore environ 1,4 Go/jour).
- Pas de passage d'une journée entière ; pas de mesure Windows (T26).
- Le CPU et le RSS affichés par le banc (3,4 à 13,6 % de CPU, 52 à 85 Mo de RSS au pic) ont été pris sous charge et ne sont pas des résultats valides ; le RSS très supérieur au budget de 25 Mo mérite sa propre mesure propre.

### Statut

**Remplacé par la mesure 2 (ci-dessus) :** après la révision du chemin d'écriture (W7), l'estimation a été recalibrée et le budget révisé à 520 Mo/jour. Ce qui suit est l'état au moment de la mesure 1.

Le budget n'est pas tenu au préréglage par défaut : conformément au plan, le travail s'est arrêté ici et les chiffres ont été rapportés au propriétaire du projet. `estimate_write_bytes_per_day` (constantes `INDEX_FACTOR`, `PAGES_PER_FLUSH`) n'a **pas** été recalibrée : son modèle provisoire donne environ 27 Mo/jour à 5 min contre 1 000 Mo/jour mesurés, et la caler sur une conception susceptible de changer (moins d'index, lots plus gros, moins de maintenances) serait prématuré. Les lignes de performance de FEATURES et du README gardent leur état « non tenu ».
