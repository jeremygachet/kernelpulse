# Mesures finales du lot 1, Linux

Mesure seule : aucun budget, aucune porte ni aucun code n'a été modifié pour obtenir ces chiffres. Verdict : **les budgets du lot 1 ne sont PAS tenus sous Linux** (CPU, RSS et écritures du collecteur ; CPU et RSS de l'interface).

## Machine et conditions

- Intel Core i7-8665U (4 coeurs / 8 threads), 31 Go de RAM, Ubuntu, noyau 7.0.0-48, GNOME sous Wayland. Rust 1.97.1, profil release. Commit de base `4fc3cf2` (branche `lot1`).
- Charge moyenne (1 min) lue avant chaque mesure : collecteur 2,50 à 10:43 (0,82 à 10:47, collecteur déjà en cours de fenêtre de 600 s ; la moyenne à 15 min restait à 8 à cause d'une compilation précédente) ; interface 3,12 à 11:02 (juste après une compilation ; 0,36 à la fin). D'autres processus KernelPulse de tâches parallèles (binaires `kernelpulse` et `kernelpulse-collector` sous un autre répertoire temporaire) étaient présents pendant la mesure du collecteur et le début de celle de l'interface ; les chiffres contiennent donc un peu de bruit (surtout inactif).
- Mesure de l'interface : écran réel (GNOME/Wayland, fenêtre visible), pas `xvfb-run`. Forcer X11 (`WAYLAND_DISPLAY` retiré) échoue au démarrage : `libxkbcommon-x11.so could not be loaded` (bibliothèque absente ; rien n'a été installé).
- Le collecteur a utilisé le dossier de données réel de l'utilisateur (base d'historique existante, mode WAL).

## Commandes

    export TMPDIR=$HOME/.cache/kp-tmp
    cargo xtask bench --target collector --secs 600
    cargo xtask bench --target gui --secs 600
    # RSS après la première notification (avertissement de démarrage « data_dir_exposed », dossier modifiable par le groupe) :
    mkdir -p "$D"; chmod 775 "$D"; KERNELPULSE_DATA_DIR="$D" target/release/kernelpulse-collector   # RSS lu dans /proc/<pid>/status toutes les 5 s pendant 150 s

`cargo xtask bench` n'a pas de `--help` (option refusée) ; ses options sont `--target`, `--binary`, `--secs`, `--interval-ms`, `--no-gate`. Échantillonnage toutes les 1000 ms.

## Résultats

| Cible | Mesure | Résultat | Budget | Verdict |
|---|---|---|---|---|
| Collecteur (600 s, 600 échantillons) | CPU, moyenne | 2,05 % d'un coeur | < 0,5 % | **ÉCHEC** |
| | CPU, p95 | 7,42 % | (sans budget) | n/a |
| | RSS, pic | 43,7 Mo | < 25 Mo | **ÉCHEC** |
| | Écritures avec WAL | 697,8 Mo/jour (extrapolé sur 10 min) | < 50 Mo/jour | **ÉCHEC** |
| | RSS après la première notification | environ 10,6 Mo (10 s), 11,6 Mo après 150 s | < 25 Mo | RÉUSSI (ce scénario seulement) |
| Interface visible (600 s, 600 échantillons) | CPU, moyenne | 5,98 % | < 2 % | **ÉCHEC** |
| | CPU, p95 | 8,38 % | (sans budget) | n/a |
| | RSS, pic | 102,8 Mo | < 80 Mo | **ÉCHEC** |
| | RSS, stable | moyenne 97,0 Mo, 90,9 Mo au début, encore en hausse jusqu'à 102,8 Mo à la fin | < 80 Mo | **ÉCHEC** |
| Interface réduite | CPU | **NON MESURÉ** | environ 0 % | non évalué |

Remarques :

- RSS stable du collecteur : deux exécutions séparées de 120 à 150 s restent à 9-12 Mo, alors que le banc de 600 s rapporte un pic de 43,7 Mo. Le banc ne conserve que le pic : l'instant et la cause du saut sont inconnus (une tâche périodique après 150 s est la piste probable). Le chiffre de la première notification est donc un minorant pour un collecteur de longue durée.
- Notification : un appel `Notify` sur le bus de session a été observé (dbus-monitor) ; une notification a donc bien été envoyée.
- Écritures du collecteur : octets écrits par le processus après le premier échantillon, WAL compris, extrapolés à 24 h. Une fenêtre de 10 min peut ne pas représenter une journée complète (rétention, regroupements), mais la marge (x14) est grande.
- L'arbre de processus de l'interface ne contenait que l'interface (pas de collecteur enfant) : 7,7 Mo/jour d'écritures.
- L'interface réduite n'a pas pu être mesurée : aucun outil de fenêtre (`xdotool`, `wmctrl`) n'est installé, la fenêtre est native Wayland (non réductible de l'extérieur) et le chemin X11 est indisponible. À refaire sur une machine avec un gestionnaire de fenêtres pilotable.

## Comparaison avec la mesure de base de T03

`docs/perf/2026-lot1-baseline.md` ne contient aucun chiffre du prototype (il ne démarrait pas sous xvfb). Le chiffre non vérifié de la spécification pour le prototype était d'environ 7 % de CPU et 125 Mo. Interface du lot 1 : 6,0 % de CPU (similaire) et 97-103 Mo (environ 20 % de moins) : mieux que l'affirmation, mais encore 3 fois le budget CPU et 1,3 fois le budget RSS. Le collecteur n'a pas de mesure de base.

## Conclusion

Aucune des familles de budgets n'est tenue sous Linux. Ces résultats ne bloquent la « porte de publication Windows » que dans la mesure où T26 doit aussi mesurer Windows ; les chiffres Linux montrent qu'un travail sur le CPU du collecteur, ses écritures (WAL) et le CPU/RSS de l'interface est nécessaire avant toute publication.
