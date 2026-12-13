# Mesures d'écriture du lot 1b (3 préréglages, base peuplée), Linux

Mesure seule : aucun code, budget ou seuil n'a été modifié pour obtenir ces chiffres. Verdict : **le budget d'écriture (< 50 Mo/jour) n'est tenu à aucun des trois préréglages de délai d'écriture sur une base peuplée**, préréglage par défaut (Équilibré, 5 min) compris. Mesuré : environ 1 000 Mo/jour à 5 min, soit 20 fois le budget. Le recalibrage de `estimate_write_bytes_per_day` n'a donc pas été fait (voir « Statut »).

## Machine et conditions

- Intel Core i7-8665U (4 cœurs / 8 threads), 31 Go de RAM, Ubuntu, noyau 7.0.0-48. Profil release de Rust. Branche `lot1` à `daa2853` (écritures par lots W4 et IPC W5 fusionnées).
- Chaque exécution a utilisé un dossier de données jetable, un dossier de configuration jetable ne contenant que `{"flush_interval_secs": N}` et un `XDG_RUNTIME_DIR` jetable (le verrou d'instance et le socket IPC ne rencontrent donc pas le collecteur que l'utilisateur fait déjà tourner). Les vraies données et les vrais réglages n'ont jamais été touchés.
- **Charge : règle non respectée.** La charge à 1 minute valait 1,24 au départ des trois exécutions (sous la règle de 1,5) mais est montée à 4-16 pendant (autre activité de la machine, plus la maintenance des trois collecteurs). Les octets écrits ne dépendent pas de la charge CPU ; les chiffres de CPU et de RSS affichés par le banc **ne sont pas** valides et ne sont pas donnés comme résultats.
- Les trois exécutions ont tourné **en parallèle** (un collecteur par préréglage, dossiers séparés) pour tenir en une heure. Elles ne partagent aucun fichier ; elles partagent le disque et le processeur.
- Les fenêtres du banc ont duré plus longtemps que demandé en temps réel (échantillonnage ralenti par la charge) : 805 s, 2 413 s et 3 590 s de vie du collecteur au lieu de 600, 1 800 et 2 700 s. Les chiffres ci-dessous utilisent la vraie fenêtre.

## Méthode (reproductible)

1. Compiler : `cargo build --release -p kernelpulse-collector`.
2. Amorce : lancer une fois le collecteur sur un dossier de données jetable vide (il crée le schéma), l'arrêter par SIGTERM.
3. Peupler (script jetable, hors dépôt ; texte conservé avec le rapport de mesure) : remplit l'amorce avec environ 30 jours de données synthétiques calquées sur la rétention Standard : 8 640 lignes système brutes (24 h à 10 s), 21 600 lignes processus brutes (6 h, 30 lignes par fenêtre de 30 s, 160 noms distincts), 43 200 lignes système à la minute (30 j), 720 à l'heure, 604 800 lignes processus à la minute (14 j x 30 noms), 43 200 à l'heure (30 j x 60 noms), 3 000 événements, 3 000 anomalies, et les 89 exécutables des processus en cours dans `known_executables` avec taille, date et SHA-256 réels, plus `meta.baseline_done` (le collecteur se comporte comme sur une installation établie). Résultat : une base de 93 Mo. La même amorce est copiée pour chaque exécution.
4. Exécuter, une par préréglage, le préréglage étant dans le `settings.json` du dossier de configuration jetable :
   `KERNELPULSE_DATA_DIR=<d> KERNELPULSE_CONFIG_DIR=<c> XDG_RUNTIME_DIR=<r> cargo xtask bench --target collector --binary target/release/kernelpulse-collector --secs <S> --no-gate`
   avec S = 600 (30 s), 1 800 (5 min), 2 700 (15 min), et, à côté, un échantillonneur lisant `write_bytes` de `/proc/<pid>/io` toutes les 0,2 s. `xtask bench` n'a pas été modifié.
5. Analyse : le collecteur écrit une ligne de journal par écriture (« history write: N rows in 1 transaction (raison) »). Une fenêtre d'écriture va de la seconde du journal -0,7 s à +1,7 s ; les octets qu'elle contient sont les « écritures du tampon » (la maintenance d'un cycle tourne juste après l'écriture, dans la même fenêtre : on ne peut pas la séparer par le temps) ; les octets hors fenêtre sont « autres ».

`write_bytes` compte les octets que le processus a salis (granularité de page, 4 Kio), WAL et point de contrôle vers le fichier principal compris. Une page salie deux fois avant d'atteindre le disque compte une fois.

## Résultats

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

## Limites

- Une machine, une exécution par préréglage, exécutions simultanées, charge supérieure à 1,5 pendant les exécutions (les octets ne dépendent pas de la charge, mais un nouveau passage séquentiel propre n'a pas été fait).
- La base est synthétique (noms tirés d'un lot de 160, valeurs aléatoires) : la dispersion des pages d'index peut différer d'un vrai historique. Une vraie base de 86 Mo existe sur cette machine et n'a volontairement pas été utilisée.
- Des fenêtres de 13 à 60 minutes extrapolées à la journée : les premières minutes sont plus lourdes (cache froid, première maintenance). Le chiffre à 30 s contient environ 10 min de mise en route sur 13 min : il surestime le chiffre « chaud » jusqu'à environ 2 fois (chaud : environ 0,4 Mo x 2 880 = 1,1 Go/jour, plus 0,15, plus 0,13, soit encore environ 1,4 Go/jour).
- Pas de passage d'une journée entière ; pas de mesure Windows (T26).
- Le CPU et le RSS affichés par le banc (3,4 à 13,6 % de CPU, 52 à 85 Mo de RSS au pic) ont été pris sous charge et ne sont pas des résultats valides ; le RSS très supérieur au budget de 25 Mo mérite sa propre mesure propre.

## Statut

Le budget n'est pas tenu au préréglage par défaut : conformément au plan, le travail s'est arrêté ici et les chiffres ont été rapportés au propriétaire du projet. `estimate_write_bytes_per_day` (constantes `INDEX_FACTOR`, `PAGES_PER_FLUSH`) n'a **pas** été recalibrée : son modèle provisoire donne environ 27 Mo/jour à 5 min contre 1 000 Mo/jour mesurés, et la caler sur une conception susceptible de changer (moins d'index, lots plus gros, moins de maintenances) serait prématuré. Les lignes de performance de FEATURES et du README gardent leur état « non tenu ».
