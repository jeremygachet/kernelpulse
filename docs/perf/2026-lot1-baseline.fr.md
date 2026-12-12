# Référence de ressources du lot 1

Outil : `cargo xtask bench` (échantillonne l'arbre de processus de la cible via sysinfo chaque seconde ; le CPU est en pourcentage d'un cœur ; les écritures disque sont les octets écrits par le processus, WAL inclus ; le chiffre en Mo/jour extrapole seulement les écritures postérieures au premier échantillon, il n'a de sens que sur une longue fenêtre de plusieurs minutes).

Budgets contrôlés par l'outil : collecteur < 0,5 % de CPU moyen, < 25 Mo de RSS, < 50 Mo/jour écrits (préréglage Standard) ; interface visible < 2 % de CPU et < 80 Mo.

## Prototype (commit `ac32076`, build release)

| Mesure | Résultat |
|---|---|
| Interface ouverte, échantillon 1 s, 5 min | **Pas encore mesuré : à mesurer en T25** |

La mesure n'a pas pu être faite sur la machine de développement : sous `xvfb-run`, le prototype plante au démarrage (`Library libxkbcommon-x11.so could not be loaded`, la bibliothèque clavier X11 n'est pas installée). Aucun paquet n'a été installé pour contourner, et le banc refuse de rapporter des chiffres pour une cible qui s'arrête avant son premier échantillon.

Le chiffre de la spécification (« environ 7 % de CPU, environ 125 Mo ») n'a jamais été produit par cet outil et reste non vérifié jusqu'à la mesure en T25, sur une machine avec affichage (ou avec `libxkbcommon-x11`) :

    cargo xtask bench --binary <chemin-du-prototype> --secs 300 --no-gate

## Reproduire

    cargo xtask bench --target collector --secs 300
    cargo xtask bench --target gui --secs 300      # exige un affichage ou xvfb-run

Les résultats sont écrits dans `target/bench/<cible>-<date>.json` ; le code de sortie est non nul en cas de dépassement de budget, sauf avec `--no-gate`.
