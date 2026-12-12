# Mesures finales du lot 1, Linux

Mesure seule : aucun budget, aucune porte ni aucun code n'a été modifié pour obtenir ces chiffres. Verdict : **les budgets ne sont PAS tenus sous Linux** pour le CPU et les écritures du collecteur, et pour le CPU et le RSS de l'interface ; le RSS du collecteur est tenu.

Remarque : une première série de mesures a été écartée car des processus KernelPulse résiduels d'un autre test tournaient sur la machine (elle donnait 2,05 % de CPU, 43,7 Mo et 697,8 Mo/jour pour le collecteur, 5,98 % et 102,8 Mo pour l'interface). Les chiffres ci-dessous sont ceux de la nouvelle série, propre.

## Machine et conditions

- Intel Core i7-8665U (4 coeurs / 8 threads), 31 Go de RAM, Ubuntu, noyau 7.0.0-48, GNOME sous Wayland. Rust 1.97.1, profil release. Commit de base `4fc3cf2` (branche `lot1`).
- Avant chaque mesure : aucun autre processus KernelPulse (`pgrep -fa kernelpulse` vide) et charge moyenne (1 min) inférieure à 1,5. Collecteur : 1,31 à 11:28 (0,27 ensuite). Interface : 0,39 à 11:39 (0,29 ensuite).
- Interface : écran réel (GNOME/Wayland, fenêtre visible), pas `xvfb-run`. Forcer X11 échoue au démarrage (`libxkbcommon-x11.so could not be loaded`, absente ; rien n'a été installé).
- Chaque mesure a utilisé un dossier de données jetable neuf (`KERNELPULSE_DATA_DIR=$HOME/.cache/kp-bench-data`), pas les données réelles de l'utilisateur. Le collecteur démarre avec un historique vide.

## Commandes

    export TMPDIR=$HOME/.cache/kp-tmp
    rm -rf $HOME/.cache/kp-bench-data; mkdir -m 700 $HOME/.cache/kp-bench-data
    KERNELPULSE_DATA_DIR=$HOME/.cache/kp-bench-data cargo xtask bench --target collector --secs 600
    (idem, dossier neuf)                             cargo xtask bench --target gui --secs 600
    # RSS après la première notification (avertissement de démarrage « data_dir_exposed », dossier modifiable par le groupe) :
    mkdir -p "$D"; chmod 775 "$D"; KERNELPULSE_DATA_DIR="$D" target/release/kernelpulse-collector   # VmRSS dans /proc/<pid>/status toutes les 5 s pendant 150 s

`cargo xtask bench` n'a pas de `--help` (refusé) ; options : `--target`, `--binary`, `--secs`, `--interval-ms`, `--no-gate`. Échantillonnage toutes les 1000 ms.

## Résultats

| Cible | Mesure | Résultat | Budget | Verdict |
|---|---|---|---|---|
| Collecteur (600 s, 600 échantillons) | CPU, moyenne | 1,85 % d'un coeur | < 0,5 % | **ÉCHEC** |
| | CPU, p95 | 6,44 % | (sans budget) | n/a |
| | RSS, pic | 12,9 Mo | < 25 Mo | **RÉUSSI** |
| | Écritures avec WAL | 586,7 Mo/jour (extrapolé sur 10 min) | < 50 Mo/jour | **ÉCHEC** |
| | RSS après la première notification | environ 10,6 Mo (10 s), 11,6 Mo (150 s) | < 25 Mo | **RÉUSSI** |
| Interface visible (600 s, 600 échantillons) | CPU, moyenne | 5,36 % | < 2 % | **ÉCHEC** |
| | CPU, p95 | 8,27 % | (sans budget) | n/a |
| | RSS, pic | 115,2 Mo | < 80 Mo | **ÉCHEC** |
| | RSS dans le temps (échantillonnage 10 s) | 100 Mo au début, 105 Mo à 3 min, 110 Mo à 5 min, 115 Mo à 10 min : croissance continue | < 80 Mo | **ÉCHEC** |
| Interface réduite | CPU | **NON MESURÉ** | environ 0 % | non évalué |

Remarques :

- RSS du collecteur : la mesure propre culmine à 12,9 Mo ; les 43,7 Mo de la mesure contaminée étaient un artefact. La courbe de RSS du collecteur n'a pas été capturée (l'échantillonneur n'a pas trouvé le processus), mais le pic la borne.
- Écritures du collecteur : octets écrits par le processus après le premier échantillon, WAL compris, extrapolés à 24 h ; 10 min peuvent ne pas représenter une journée (rétention, regroupements), mais la marge (environ x12) est grande. Une base neuve et vide est un cas favorable.
- L'arbre de processus de l'interface ne contenait que l'interface : 7,7 Mo/jour d'écritures. Son RSS croît d'environ 1,5 Mo par minute sur la mesure et ne s'était pas stabilisé : fuite ou cache non borné possible, à étudier.
- Interface réduite non mesurable : fenêtre Wayland native, `Eval` de GNOME Shell désactivé, aucun `xdotool`, `wmctrl`, `ydotool` ou `wtype` installé, pas d'option de démarrage réduit dans KernelPulse, chemin X11 indisponible.

## Comparaison avec la mesure de base de T03

`docs/perf/2026-lot1-baseline.md` ne contient aucun chiffre du prototype (il ne démarrait pas sous xvfb). Le chiffre non vérifié de la spécification était d'environ 7 % de CPU et 125 Mo. Interface du lot 1 : 5,4 % de CPU (similaire) et 100-115 Mo (moins), soit 2,7 fois le budget CPU et 1,4 fois le budget RSS. Le collecteur n'a pas de mesure de base.

## Conclusion

Les budgets ne sont pas tenus sous Linux pour le CPU et les écritures du collecteur, ni pour le CPU et le RSS de l'interface. Un travail est nécessaire avant toute publication ; T26 doit aussi mesurer Windows.
