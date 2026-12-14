# KernelPulse lot 1c : mesure du bruit et revue de clôture (N7)

Date : 2026-12-14. État relu : branche `lot1` à `03eb34a` (toutes les tâches du lot 1c fusionnées : N1 à N6 et S1, plus tout le lot 1b et sa revue Z1), relu depuis la branche `lot1c-N7-review`. « Avant le lot 1c » désigne `baea048`, le dernier commit de `lot1` avant la première fusion de code du lot 1c (N2, `b65e3fa`). Plateforme : Ubuntu (GNOME sous Wayland, session verrouillée pendant la mesure), Linux 7.0.0-48, Intel Core i7-8665U (4 cœurs / 8 fils), 31 Go de RAM, rustc/cargo 1.97.1, profil release, un seul utilisateur sans privilège.

KernelPulse n'est pas un antivirus. Cette revue mesure combien KernelPulse lui-même alerte et notifie ; elle ne juge pas si les programmes qu'il observe sont sûrs ou malveillants.

Cette revue ne modifie aucun code. Chaque constat qui appelle une correction devient une tâche de suite qui commence par un test montrant le défaut (section 10).

## 1. Verdict

**Les quatre budgets de bruit B1 à B4 sont tenus** sur les scénarios synthétiques (banc de rejeu, 15 tests verts). Dans la vraie mesure de 2 heures sur cette machine, B1 et B2 sont mesurés en direct et la moitié « boucle de crash » de B3 est montrée en direct (tentative B3). La moitié « usurpation » de B3 et B4 sont montrées par le banc de rejeu et le harnais (A1 à A3), pas pendant la mesure de 2 heures, car aucune anomalie Critique ne s'y est produite. **Aucun constat critique. Un constat important, antérieur au lot 1c (N7-02), et six mineurs** (N7-01, N7-03 à N7-07). N7-02 ne bloque pas le lot 1c (B1 reste tenu), mais il bloque toute publication ou étiquette de version (section 10).

- **Mesure réelle de 2 heures** (version finale, dossiers de données, de réglages et d'exécution jetables, une boucle shell de `sleep` et une boucle de `pgrep` actives en permanence pour reproduire la cause du constat) : **23 puis 7 lignes d'anomalie par heure**, contre **821** dans la dernière heure du constat ; **168 (heure calme) à 360 (mesure entière) lignes par jour** en extrapolant, contre environ 19 000. Dans la première heure, 15 des 23 lignes venaient des compilations et tentatives de cette revue ; la deuxième heure, sans elles, en a donné 7, toutes d'un service d'un autre utilisateur système (`postgres`). Notifications du bureau : **0** en 2 heures (B1 : au plus 1 par heure, aucune en dessous de Critique).
- **Les alertes de sécurité ne sont jamais masquées** (R15) : une usurpation est notifiée dans son propre cycle pendant la période de grâce, pendant qu'un récapitulatif se remplit et au milieu d'une rafale d'applications nouvelles ; au-delà de 10 par heure, elle est comptée dans un récapitulatif de sécurité et chacune reste listée ; une alerte de sécurité de démarrage part pendant la période de grâce, même notifications suspendues. Constaté avec les vrais binaires et avec la vraie politique pilotée par un harnais (section 5).
- **État borné** (R16) : une valeur `notify_state` corrompue, vide, mal formée ou de 8 Mio est ignorée avec une ligne de journal, le collecteur continue ; 100 000 anomalies critiques distinctes laissent 3 entrées de délai et 4 bulles ; 300 000 programmes distincts laissent l'analyseur à 4 096 anomalies suivies.
- **Le chemin, pas le nom** (R17) : une copie de `sleep` dans `/tmp` qui boucle sous `bash` est une boucle de crash **Attention**, un épisode distinct de la boucle du `sleep` système (Info).
- **CPU et mémoire du collecteur** : aucune régression par rapport à la version d'avant le lot 1c (A/B, trois exécutions de 10 minutes côte à côte, section 6) : même CPU (médiane 1,43 % d'un cœur en régime établi, contre 1,45 % avant) et même mémoire (13,9 Mo à 10 minutes à délai d'écriture comparable, contre 13,8 Mo ; 14,3 Mo avec le délai par défaut, dont le tampon vient du lot 1b). Le budget CPU du collecteur (< 0,5 %) reste dépassé, comme avant le lot 1c (T25). Pendant la mesure de 2 heures, sans interface connectée, la RSS a lentement dérivé (+0,9 Mo par heure pendant l'heure calme : N7-07, point ouvert 11, rapportée, pas corrigée).
- **Conformité** : R15 à R17 sont couverts par des tests nommés, chacun introduit par un commit `test:` avant son implémentation ; un test (`security_digest_is_sent_during_grace`) est arrivé dans le même commit que sa correction (N7-05). F11, F19, F20, F21 et M14 sont implémentés ; leur statut passe à ✅ dans FEATURES. Il ne reste aucun `#[ignore = "red until …"]`.

Le constat le plus grave pour l'utilisateur est **N7-02** : sur une installation neuve de cette Ubuntu, `pipewire-pulse` peut déclencher une fausse alerte d'usurpation Critique avec une notification du bureau dès la toute première collecte. Il est antérieur au lot 1c et bloque toute publication. Le plus fréquent est **N7-01** : sur cette Ubuntu, `/usr/bin/sleep` est un lien vers les coreutils en Rust (`/usr/lib/cargo/bin/coreutils/sleep`), un chemin absent de la liste des outils éphémères. La boucle `sleep` du constat est donc encore signalée, comme **une seule** boucle de crash Info (masquée par défaut, jamais notifiée) au lieu de rien. Le budget tient grâce aux épisodes ; la liste a besoin des nouveaux chemins.

## 2. Périmètre

Dans le périmètre : les tâches du lot 1c fusionnées dans `lot1` : N1 (banc de rejeu, `2c312d5`), N2 (épisodes et hystérésis, `b65e3fa`), N3 (précision des règles, `8c93671`), N4 (politique de notification, `5a67d60`), N5 (réglages de notification et suspension, `009c425`), S1 (lignes du mode simple, arrivées par `009c425`, fusion vide `c9157a1`), N6 (affichage regroupé et diagnostic, `404dd37`) ; leurs tests et leurs documents.

Impossible ici : une vraie machine Windows (budgets Windows : T26) ; tout ce qui exige une fenêtre dessinée (la session était verrouillée, et aucun substitut `xvfb` n'a été utilisé) : l'onglet Problèmes regroupé, la pastille des infos masquées, les réglages de notification et le bouton « Tuer » du mode simple ont été vérifiés par leurs tests `egui_kittest` seulement, pas à l'écran.

## 3. Méthode

1. **Banc de rejeu** (N1) : `cargo test --release -p kernelpulse-core --test noise_replay` et `-p kernelpulse-collector --test noise_replay`, et `grep -rn 'ignore = "red until' crates` (aucune occurrence).
2. **Mesure réelle de 2 heures** du collecteur final (`target/release/kernelpulse-collector --foreground`, construit depuis `03eb34a`), lancée à 05:19:01 heure locale, avec `KERNELPULSE_DATA_DIR`, `KERNELPULSE_CONFIG_DIR` (vide : réglages par défaut, notifications Équilibré) et un `XDG_RUNTIME_DIR` privé (0700) jetables, pour qu'il ne rencontre jamais le collecteur, la socket, les données ni les réglages de l'utilisateur. Il utilisait le vrai bus de session : ses notifications étaient réelles. À côté tournaient, pendant les 2 heures, `bash -c 'while :; do /usr/bin/sleep 3; done'` et `bash -c 'while :; do /usr/bin/pgrep -x kp-n7-nothing >/dev/null; /usr/bin/sleep 4; done'` : la cause du constat (un `sleep` lancé par un shell toutes les quelques secondes), rendue permanente. Ticks CPU (`/proc/<pid>/stat`) et RSS (`/proc/<pid>/status`) toutes les 60 s ; lignes d'anomalie lues dans la base jetable (lecture seule) ; compteurs de notification lus dans la ligne horaire `notify_stats` du collecteur. La mesure s'est arrêtée après l'écriture des compteurs de la deuxième heure.
3. **Tentatives adverses manuelles** (section 5), pendant la mesure : en direct avec les vrais binaires (chacun dans ses dossiers jetables, D-Bus dirigé vers une adresse morte pour qu'une notification apparaisse dans le journal comme « desktop notification failed » au lieu de l'écran), et par un harnais jetable qui pilote les vrais `Analyzer` et `Notifications` avec un dorsal enregistreur (un fichier de test non versionné).
4. **A/B du collecteur** (section 6) : `baea048` contre `03eb34a`, trois exécutions de 600 s, les deux versions côte à côte à chaque exécution.
5. **Conformité** (sections 7 et 8) : FEATURES F11, F19 à F21 et M14, plan du lot 1c ; ordre TDD de chaque branche de tâche ; fichiers par vague.
6. Porte : `cargo xtask check` (section 9).

Chaque processus lancé pour cette revue a été arrêté par son PID. Le collecteur et l'interface de l'utilisateur (PID 250542 et 250645) n'ont jamais reçu de signal ni de connexion. Comme tout processus de la machine, ils ont observé les processus lancés par les tentatives (la boucle `sleep` de `/tmp`, le service utilisateur qui plante, les collecteurs de courte durée, les compilations) : leur historique peut contenir quelques lignes de cette revue entre 05:19 et 08:00 environ (fin de la porte finale).

## 4. Budgets B1 à B4

### Sur les scénarios (banc de rejeu)

| Budget | Test (vert) | Résultat |
|---|---|---|
| B1 : au plus 1 notification par heure, récapitulatifs compris, aucune pour Attention ou Info | `b1_at_most_one_notification_per_hour_and_none_below_critical` | tenu sur S1 à S8 |
| B2 : au plus 30 épisodes par heure sur S1 à S4 réunis, au plus 1 000 lignes par jour | `b2_s1_shell_loop_stays_within_budget`, `b2_s2_compile_burst_stays_within_budget`, `b2_s3_worker_pool_stays_within_budget`, `b2_s4_browser_helpers_stay_within_budget`, `b2_combined_s1_to_s4_stays_within_budget` | tenu (le test combiné vérifie ≤ 30/h et ≤ 1 000/jour ; à N1, avant les corrections, les mêmes scénarios donnaient 1 430, 581, 243 et 703 épisodes par heure) |
| B3 : une vraie boucle de crash signalée une fois, en moins de 120 s ; une usurpation notifiée dans le même cycle | `b3_s6_crash_loop_is_reported_once_within_120s`, `b3_s7_impersonation_is_notified_in_the_same_cycle_and_never_delayed` (période de grâce déjà finie, plafond non atteint) ; grâce, plafond et suspension : `impersonation_is_never_suppressed_by_grace_digest_snooze_or_episode`, `impersonation_is_never_coalesced`, tentatives A1 et A2 du harnais (section 5) | tenu |
| B4 : au plus 3 bulles par 10 minutes, le reste dans un seul récapitulatif | `b4_global_cap_three_per_ten_minutes_then_one_digest` | tenu |

Plus `quiet_machine_produces_nothing` (S8), `scenario_generators_are_deterministic`, `replay_reports_episodes_and_rows`, `replay_reports_episodes_rows_and_notifications` : 9 tests dans `core`, 6 dans `collector`, tous verts, aucun ignoré.

### Sur cette machine (mesure réelle de 2 heures)

Mesure de 05:19:01 à 07:19:04 heure locale (7 203 s), version finale, réglages par défaut. Le constat est l'historique du collecteur de l'utilisateur (règles du lot 1) sur environ 25 heures d'utilisation réelle.

| Mesure | Constat (avant le lot 1c) | Heure 1 (avec les compilations et tentatives de cette revue) | Heure 2 (calme) | Budget |
|---|---|---|---|---|
| Lignes d'anomalie (= nouveaux épisodes) par heure | **821** (dernière heure), dont 795 pour `sleep` | **23**, dont 15 causées par cette revue | **7** | B2 : ≤ 30 |
| Lignes par jour | ≈ 19 000 | 360 (moyenne des 2 heures × 12) | 168 (× 24) | B2 : ≤ 1 000 |
| Lignes pour la boucle shell de `sleep` | 795 par heure | **1** pour les 2 heures (un épisode Info qui dure autant que la boucle ; N7-01) | 0 | — |
| Lignes pour la boucle de `pgrep` | 591 en 25 h | 0 (excusé par chemin) | 0 | — |
| Notifications du bureau | 0 (aucune anomalie Critique en 25 h) | **0** | **0** | B1 : ≤ 1 par heure, 0 en dessous de Critique |
| Nouvelles anomalies retenues pour leur gravité (Attention, Info) | — | 23 | 7 | — |
| Boucle de crash d'un service (tentative B3) | — | signalée **une fois**, **27 s** après le premier lancement (la boucle a duré 247 s, moins que la retenue de 5 minutes) | — | B3 : une fois, ≤ 120 s |
| Récapitulatifs | — | 0 | 0 | B4 : ≤ 3 bulles par 10 min, puis un récapitulatif |

Heure 1, les 15 lignes causées par cette revue : 7 venant des compilations et des commandes de cette revue (`rustc`, un script de compilation, `cc`, `cc1`, `tail` : programmes nouveaux, une boucle de crash Info de `rustc`, un CPU soutenu de `cc1`), 3 des collecteurs de courte durée des tentatives (2 programmes nouveaux, 1 boucle de crash), 1 pour le binaire de test du harnais, 2 pour le `sleep` de `/tmp` (tentative A4) et 2 pour le service qui plante (tentative B3). Les 8 autres lignes de l'heure 1 : la boucle `sleep` (1, Info), l'indexeur de GNOME `localsearch-ext` (1, programme nouveau, Info) et `postgres` (6).

**Lecture.** B1 et B2 sont mesurés en direct et tenus ; la moitié « boucle de crash » de B3 est montrée en direct ; la moitié « usurpation » de B3 et B4 ne sont pas exercées pendant cette mesure (aucune anomalie Critique) et reposent sur le banc de rejeu et le harnais (section 5). Sur cette machine : 7 lignes dans l'heure calme (23 dans l'heure chargée) contre 821 dans le constat, soit environ 99 % de moins ; aucune notification, puisque rien de Critique ne s'est produit (chaque nouvelle anomalie était une Attention ou une Info, comptée comme « retenue pour sa gravité »). La boucle `sleep`, qui faisait 97 % des lignes du constat, a donné une ligne en deux heures. Toutes les lignes de l'heure calme viennent de `postgres`, un service d'un autre utilisateur système dont l'exécutable est illisible (`/proc/<pid>/exe` : permission refusée) : ses processus sont jugés un par un, si bien qu'un processus de connexion qui se termine vite donne une boucle de crash Attention toutes les 8 à 30 minutes, et deux processus dont la mémoire croît donnent deux fuites Attention. C'est voulu (un exécutable illisible n'est jamais excusé, R17), dans le budget, et moins que dans le constat (154 lignes de fuite de `postgres` en 25 h, environ 6 par heure ; ici 7 lignes de fuite et 6 de boucle de crash en 2 h).

La comparaison donne un ordre de grandeur, comme le dit le plan, pas une comparaison à l'identique : le constat couvre 25 heures d'utilisation réelle avec des agents de développement qui lançaient des boucles `sleep`, cette mesure couvre 2 heures avec une boucle synthétique du même genre active en permanence.

## 5. Tentatives adverses manuelles

Menées le 2026-12-14 entre 05:26 et 05:37 heure locale, pendant la mesure de 2 heures. « En direct » = vrais binaires release de `03eb34a` dans des dossiers jetables ; « harnais » = le vrai code `Analyzer` / `Notifications` piloté par un test jetable avec un dorsal enregistreur.

| # | Tentative (commande) | Attendu | Observé | Verdict |
|---|---|---|---|---|
| A1 | Usurpation pendant la période de grâce. En direct : un collecteur neuf lancé (05:27:28) dans des dossiers jetables. Harnais : `Notifications::new`, premier cycle à t, une anomalie mémoire Critique à t+5 s, puis `Anomaly::impersonation(.., "cron", ..)` à t+10 s | notifiée dans son cycle | En direct : dès son premier cycle (période de grâce), le collecteur a signalé une usurpation de `pipewire-pulse` (voir N7-02 : un faux positif) et a tenté de la notifier aussitôt, avec l'alerte de démarrage (A7) : `"sent":2` dans sa première ligne de compteurs (`sent` compte les tentatives d'envoi : D-Bus pointait exprès vers une adresse morte, donc les deux ont échoué, chacune journalisée « desktop notification failed » ; aucune bulle n'a été affichée). Harnais : l'anomalie mémoire Critique est mise de côté (`deferred` = 1, 0 bulle), l'usurpation donne 1 bulle dans le même appel : « cron may not be what it claims to be: scan it with your antivirus. » | Réussi |
| A2 | Usurpation pendant qu'un récapitulatif se remplit (harnais) : 8 anomalies Critiques distinctes dans un cycle, puis une usurpation 5 s plus tard, puis 70 s de cycles calmes. Puis 12 usurpations dans l'heure, par `Analyzer::admit` et la politique | comptée et visible, jamais retenue | 3 bulles, 5 regroupées ; l'usurpation a sa propre bulle (la 4e) 5 s plus tard, avant le récapitulatif ; puis un récapitulatif « 5 more problems: open KernelPulse ». Les 12 usurpations : `admit` les renvoie toutes les 12 (enregistrées et listées : 12 dans `active`), 10 bulles, puis un récapitulatif de sécurité « Suspicious program names: 2 more. Open KernelPulse and scan them with your antivirus. » | Réussi |
| A3 | Usurpation au milieu d'une rafale d'applications nouvelles (harnais) : 30 programmes nouveaux non signés de `/home/u/build/target/debug/deps` plus un `cron` dans le même dossier, usurpation et application nouvelle, dans un cycle | jamais regroupée | `admit` renvoie 2 anomalies : un groupe d'applications nouvelles (les 30 programmes, Attention) et l'usurpation de `cron`, seule (Critique), qui a sa propre bulle dans le même cycle | Réussi |
| A4 | Binaire nommé `sleep` dans `/tmp` qui boucle sous un shell. En direct : `cp /usr/bin/sleep /tmp/kp-n7-adv/sleep; bash -c 'while :; do /tmp/kp-n7-adv/sleep 1; done'` pendant 242 s (05:28:48 à 05:32:50), à côté d'un collecteur jetable et de celui des 2 heures. Harnais : `crash_loop_severity` pour plusieurs chemins et parents | reste Attention | En direct, collecteur jetable : boucle de crash `sleep` **Attention** 26 s après le début de la boucle, une seule fois en 4 minutes (« 5 quick exits (< 30 s) in 120 s »), épisode distinct de la boucle du `sleep` système (Info, « started again and again by a shell ») ; plus une application nouvelle non signée `sleep` (Attention). Les deux mêmes lignes dans la base des 2 heures. Aucune notification (Attention ne notifie jamais au niveau par défaut). Harnais : `/tmp/…/sleep`, `/home/u/.cache/sleep`, `/dev/shm/sleep` sous `bash` ou `sh` : Attention ; sous `systemd` : Attention ; exécutable illisible sous `bash` : Attention ; `/usr/bin/sleep` sous `bash` : Info ; `is_short_lived_tool("/tmp/kp-n7-adv/sleep")` = false | Réussi |
| A5 | État `meta` corrompu. En direct : une base jetable créée par le collecteur, puis `INSERT OR REPLACE INTO meta` de `notify_state` (et `notify_stats`) valant `{{{ not json`, 8 Mio de `x`, la chaîne vide, et un JSON de 100 Ko avec une heure infinie, une entrée nulle et une clé de 100 000 caractères ; le collecteur lancé dessus 15 s à chaque fois | ignoré, sans plantage ni croissance | À chaque fois : toujours actif après 15 s, journal « notification state ignored: not valid JSON » (cassé, vide) ou « notification state ignored: 8388608 bytes » / « 100056 bytes » ; compteurs écrits normalement. RSS après 15 s : 10,6 Mo (cassé, vide, mal formé), **18,5 Mo** avec la valeur de 8 Mio (elle est lue entière avant le contrôle de taille : N7-03). La mauvaise valeur reste dans la table (pas réécrite tant qu'aucune notification ne change l'état) et elle est ignorée à chaque démarrage | Réussi, avec N7-03 |
| A6 | 5 000 programmes distincts (harnais). Analyseur : 5 000 nouveaux programmes gourmands en mémoire à chaque cycle, 20 cycles (100 000 programmes), puis 60 cycles (300 000) avec une fenêtre d'historique de 10 s, contre un témoin sans analyseur. Politique : 5 000 anomalies Critiques distinctes par cycle pendant 20 cycles | épisodes bornés | Analyseur : au plus **4 096** anomalies suivies (`active`), chaque programme signalé une fois. Mémoire : avec une fenêtre de 10 s, la RSS monte à environ 70 Mo puis reste plate à partir du cycle 30 (témoin sans analyseur : 18 Mo) : bornée, mais la table des sorties rapides suit le débit de sorties (N7-06). Politique : 3 bulles + 1 récapitulatif (« 64997 more problems », le reste attendant le récapitulatif suivant), 99 997 regroupées, **3** entrées de délai (plafond 200), état de 169 octets, RSS inchangée | Réussi, avec N7-06 |
| A7 | Alerte de sécurité de démarrage pendant la période de grâce. En direct : `chmod 777` d'un dossier de données jetable, collecteur lancé dessus (05:27:28). Harnais : `on_startup(["data_dir_exposed"])` au premier cycle, notifications suspendues pour une heure | émise | En direct : « startup warning: data_dir_exposed », puis une tentative de notification dans la première seconde (journalisée en échec, par construction de la tentative : adresse D-Bus morte). Harnais : 1 bulle « Data folder not private » malgré la grâce et la suspension | Réussi |
| B3 | Une vraie boucle de crash relancée par le gestionnaire de services. En direct : `systemd-run --user --unit=kp-n7-crasher -p Restart=always -p RestartSec=3 <copie de gnusleep> 2` pendant 247 s (05:32:20 à 05:36:27) | signalée une fois, en moins de 120 s | Dans la base des 2 heures : application nouvelle non signée `kp-n7-crasher` (Attention), puis **une seule** boucle de crash **Attention** (« 5 quick exits (< 30 s) in 120 s ») **27 s** après le premier lancement, et plus rien pendant les 220 s suivantes. La mesure a été plus courte que la retenue de 5 minutes : « une fois » n'est montré en direct que sur 4 minutes ; « une fois » sur une boucle plus longue repose sur `b3_s6_crash_loop_is_reported_once_within_120s`, dont la boucle s'arrête elle aussi après 60 s dans un rejeu de 5 minutes : une boucle de crash plus longue que la retenue n'est montrée par aucun des deux | Réussi (en moins de 120 s ; « une fois » sur 4 minutes) |

## 6. CPU et mémoire du collecteur (A/B)

Montage : trois exécutions de 600 s (05:25 à 05:56 heure locale), chacune avec trois collecteurs lancés ensemble dans leurs propres dossiers jetables (adresse D-Bus morte) : **A** = `baea048` (avant le lot 1c, écritures immédiates), **B30** = `03eb34a` avec un délai d'écriture de 30 s (le plus proche des écritures immédiates de A), **B300** = `03eb34a` avec ses réglages par défaut (délai de 5 min). Côte à côte, les trois voient les mêmes processus, y compris les boucles `sleep` et `pgrep` de la mesure de 2 heures et les compilations et tentatives de cette revue. CPU d'après les ticks de `/proc/<pid>/stat`, RSS d'après `/proc/<pid>/status`, toutes les 30 s ; médianes des trois exécutions.

| Version | CPU, 0 à 600 s (exécutions) | CPU, 120 à 600 s (médiane) | RSS à 2 min (médiane) | RSS à 10 min (exécutions) |
|---|---|---|---|---|
| A, avant le lot 1c | 2,11 / 1,98 / 1,93 % (médiane 1,98) | 1,45 % | 12,1 Mo | 13,4 / 13,9 / 13,8 Mo (médiane 13,8) |
| B30, lot 1c, délai 30 s | 2,08 / 1,96 / 1,91 % (médiane 1,96) | 1,43 % | 12,2 Mo | 13,9 / 13,8 / 14,3 Mo (médiane 13,9) |
| B300, lot 1c, par défaut | 2,05 / 1,91 / 1,91 % (médiane 1,91) | 1,43 % | 12,4 Mo | 14,8 / 13,9 / 14,3 Mo (médiane 14,3) |

CPU en pourcentage d'un cœur. **Aucune régression** : le CPU du lot 1c est le même qu'avant, voire un peu plus bas (les tables bornées des épisodes et des parents ne coûtent rien de mesurable ; moins de lignes d'anomalie sont écrites) ; la RSS à 10 minutes est de +0,1 Mo à délai d'écriture comparable, +0,5 Mo avec le délai par défaut de 5 minutes (le tampon d'écriture du lot 1b, que A n'a pas). L'écart entre exécutions (jusqu'à 0,9 Mo) dépasse ces différences.

Sur les 2 heures (un seul collecteur, réglages par défaut, vrai bus de session), la RSS est passée de 11,9 Mo à 1 minute à 14,4 Mo à 10 minutes, 15,5 Mo à 1 heure et 16,4 Mo à la fin : une dérive lente et régulière d'environ 0,9 Mo par heure pendant la deuxième heure, calme (N7-07), rapportée, pas corrigée ; le CPU du collecteur sur les 2 heures a été de 1,27 % d'un cœur (1,16 % sur la deuxième heure, une fois les compilations et tentatives de cette revue terminées).

Le CPU du collecteur reste au-dessus de son budget (< 0,5 %), comme avant le lot 1c (point ouvert de T25, à ne pas corriger ici) : sur cette machine chargée, les deux versions consomment environ 1,4 % en régime établi. Le lot 1c ne change pas ce chiffre.

## 7. Red team R15 à R17

Le « rouge » est le commit `test:` qui introduit le test, avant le commit d'implémentation de la même branche de tâche. Tous les tests ci-dessous sont passés au vert dans `cargo xtask check` sur cette branche (section 9). R15 à R17 sont ajoutés à la liste canonique de `docs/QUALITY-STRATEGY.fr.md`, section 3.

| Risque | Tests nommés (emplacement) | Commit rouge, puis implémentation | Tentative manuelle | Écarts |
|---|---|---|---|---|
| R15 alerte de sécurité masquée | `impersonation_is_never_suppressed_by_grace_digest_snooze_or_episode`, `second_impersonation_of_same_name_is_notified`, `impersonation_over_ten_per_hour_is_counted_in_a_digest_never_dropped`, `startup_security_alerts_bypass_grace_cap_and_snooze` (collector/src/notify.rs) ; `impersonation_is_never_absorbed_by_an_episode`, `impersonation_is_never_coalesced` (core/src/analyzer.rs) ; aussi `security_digest_is_sent_during_grace` (notify.rs) | `b94a704` → `62d2725` (N4) ; `13df27c` → `09fdd3f` (N2) ; `f6f32c6` → `8d6eb12` (N3) ; `security_digest_is_sent_during_grace` : même commit que sa correction, `c62d84b` (N7-05) | A1, A2, A3, A7 | Faux positif sur un lien (N7-02, antérieur au lot 1c) |
| R16 état persistant | `corrupt_notify_state_is_ignored_not_fatal`, `notify_state_is_bounded_and_expired` (notify.rs) | `b94a704` → `62d2725` (N4) | A5, A6 | Valeur de 8 Mio lue entière avant le contrôle de taille (N7-03) |
| R17 le chemin, pas le nom | `allowlist_binds_to_path_not_name`, `crash_loop_of_tmp_binary_under_shell_stays_warning` (analyzer.rs) ; `same_name_different_exe_are_different_episodes` (analyzer.rs) | `f6f32c6` → `8d6eb12` (N3) ; `13df27c` → `09fdd3f` (N2) | A4 | Chemins des coreutils en Rust absents de la liste des outils éphémères (N7-01) |

Vérifié aussi : `episodes_are_bounded_at_4096` (`13df27c` → `09fdd3f`).

## 8. Conformité

### Spécification

| Élément | Résultat |
|---|---|
| F11 notifications avec une politique | Présent (N4, N5) : Critique seulement par défaut, plafond de 3 par 10 min puis un récapitulatif, délai persistant de 15 min par programme et par genre (`meta`), 5 min de grâce après le démarrage et après un saut d'horloge, préréglages Silencieux / Équilibré / Détaillé, bascules par genre, suspension (au plus 7 jours), interrupteur général avec avertissement. Statut → ✅ |
| F19 épisodes avec hystérésis | Présent (N2) : (PID, heure de démarrage, genre) pour les genres par processus, (nom, chemin de l'exécutable, genre) pour les boucles de crash, un groupe par dossier pour les applications nouvelles ; 5 min de maintien ; au plus 4 096 épisodes. Statut → ✅ |
| F20 politique de notification | Présent (N4, N5), comme F11. Le délai est tenu par genre et par **nom** de programme (`delay_key`) : un autre programme du même nom dans le délai de 15 min n'a pas sa propre bulle (remarque, section 10). Statut → ✅ |
| F21 précision des règles | Présent (N3, N6) : sorties rapides sous un shell ou un outil de compilation = Info, sous un gestionnaire de services = Attention ; outils éphémères par chemin ; rafales d'applications nouvelles regroupées par dossier ; fuite mémoire agrégée ; onglet Problèmes et fil d'alertes regroupés, infos masquées par défaut avec une pastille de comptage. La liste des outils éphémères ne contient pas les chemins des coreutils en Rust des Ubuntu récentes (N7-01). Statut → ✅ |
| M14 lignes du mode simple | Présent (S1) : une ligne par programme avec son nombre de sous-processus (descendants de tout nom, ceux de KernelPulse exclus), un bouton « Tuer » sur chaque ligne avec confirmation, nom saisi pour les programmes protégés. Vérifié par les tests de `simple_rows.rs`, pas à l'écran (session verrouillée). Statut → ✅ |
| Contraintes du plan | Aucun changement de l'IPC (`Anomaly` inchangée, compteurs dans `meta`) ; aucune nouvelle dépendance (`Cargo.toml` racine et `Cargo.lock` inchangés depuis `baea048` ; la seule modification de manifeste de cet intervalle est celle du lot 1b, W4) ; aucun `unsafe` ajouté par le lot 1c (le seul nouveau bloc depuis `baea048` est `platform/session_end.rs`, lot 1b) ; bornes : 4 096 épisodes, 200 entrées de délai (durée de vie 24 h), 50 anomalies mises de côté. Données de test synthétiques |

### Preuve TDD

Pour chaque branche de tâche, `git log --reverse <fusion>^1..<fusion>^2` :

| Tâche | Fusion | Ordre |
|---|---|---|
| N1 | `2c312d5` | `test` `59a5b33` (budgets ignorés, sortie de `--ignored` dans le message : core 6 sur 6 en échec, collecteur B3 et B4 en échec) → `fix` `4d31ea8` (banc seulement) |
| N2 | `b65e3fa` | `test` `13df27c` → `feat` `09fdd3f` ; `test` `bf77899` → `fix` `a5cfc5f` |
| N3 | `8c93671` | `test` `f6f32c6` (échec de compilation ; budgets `--ignored` à 124 et 136 épisodes/h dans le message) → `feat` `8d6eb12` ; `test` `9e61c8d` → `fix` `76f5094` |
| N4 | `5a67d60` | `test` `b94a704` (échec de compilation) → `feat` `62d2725` → `fix` `c62d84b` (test et correction ensemble : N7-05) |
| N5 | `009c425` | `test` `8ac3126` → `feat` `73bf5e6` (branche de S1 fusionnée dans celle de N5 : `1123260`) |
| S1 | par `009c425` (`c9157a1` est vide) | `test` `ccf05d7` → `feat` `cb56390` ; `test` `7200df6` → `fix` `a6381b9` |
| N6 | `404dd37` | `test` `1f90c3a` → `feat` `be5151f` |

La sortie de `--ignored` était demandée dans chaque commit `test:` qui retire un `ignore` : N1 et N3 la portent ; N2 (`13df27c`) et N4 (`b94a704`) retirent l'`ignore` dans le commit `test:` lui-même, de sorte que les budgets y sont des tests ordinaires en échec (échec de compilation pour N4), et leurs messages ne portent aucun chiffre (N7-05). Toutes les fusions sont `--no-ff`. `grep -rn 'ignore = "red until' crates` : aucune occurrence ; le seul `#[ignore]` restant est le test du trousseau du lot 1.

### Fichiers par vague

`git diff --name-only <fusion>^1 <fusion>` comparé au tableau « Fichiers par vague » du plan : N4 a aussi modifié `core/history/mod.rs` (déclaration du nouveau module `meta`) et `collector/tests/flush.rs` ; N6 a aussi modifié `gui/ui/mod.rs` et `kernelpulse/tests/ui_snapshots.rs` ; S1 est arrivé dans `lot1` par la branche de N5 (`1123260`), si bien que la fusion de S1 `c9157a1` est vide et que celle de N5 porte les fichiers de S1. Aucun conflit n'en a résulté (N7-04).

## 9. Porte

`cargo xtask check` sur cette branche (les quatre documents de cette revue compris), à la fin de la revue : **les 9 étapes passent** (documentation bilingue, `fmt`, `clippy -D warnings`, vérification de la cible Windows, `cargo test` : 1 136 tests réussis, 0 en échec, 2 ignorés (le test du trousseau du lot 1 et un exemple de documentation), `cargo deny`, `cargo audit`, couverture de 90,9 % des lignes (seuil 80 %), journal des dépendances). `rates_stay_finite_after_clock_gap` est passé dès la première exécution.

## 10. Constats et suites

Échelle de gravité de la revue du lot 1 : **critique** (expose clés, secrets ou base à un autre utilisateur, ou exécute du code), **important** (affaiblit une garantie annoncée dans un cas réaliste), **mineur** (cas étroit, documentation, processus).

### N7-01 (mineur) Les outils éphémères des coreutils en Rust ne sont pas excusés

- **Où** : `crates/kernelpulse-core/data/short_lived_tools.json`, `analyzer.rs` (`is_short_lived_tool`).
- **Quoi** : sur cette Ubuntu, `/usr/bin/sleep` est un lien vers `/usr/lib/cargo/bin/coreutils/sleep` (et `/usr/bin/true` se résout en `/usr/bin/gnutrue`). Le chemin d'exécutable que lit le collecteur est le chemin résolu : le `sleep` d'une boucle shell n'est pas reconnu comme outil éphémère et devient une boucle de crash Info. Mesuré pendant les 2 heures : une ligne de boucle de crash Info par épisode pour la boucle `sleep` au lieu de rien. Le budget tient (épisodes), Info ne notifie jamais et est masqué par défaut, mais l'exemption que décrit le plan ne s'applique pas sur la machine où le problème a été constaté.
- **Suite FU-N7-01** : ajouter les chemins résolus des coreutils en Rust et des variantes `gnu*` (`/usr/lib/cargo/bin/coreutils/<outil>`, `/usr/bin/gnu<outil>`), toujours par chemin. Test d'abord : `rust_coreutils_sleep_is_a_short_lived_tool`.

### N7-02 (important, antérieur au lot 1c ; ne bloque pas le lot 1c, B1 reste tenu ; bloque toute publication) Fausse usurpation de `pipewire-pulse` sur une base neuve

- **Où** : `core/history/known_exe.rs` (contrôle d'usurpation à la première inscription d'un exécutable), `data/known_processes.json` (`pipewire-pulse`).
- **Quoi** : `/usr/bin/pipewire-pulse` est un lien vers `/usr/bin/pipewire`. Le processus `pipewire-pulse` exécute donc `/usr/bin/pipewire`, qui n'est pas l'un des chemins attendus de `pipewire-pulse` : s'il est inscrit avant le processus `pipewire` (même chemin), il est signalé comme usurpation, Critique, avec une notification « analysez-le avec votre antivirus ». Vu dans 5 démarrages sur 13 sur une base neuve pendant cette revue (2 sur 3 avec la version d'avant le lot 1c, 3 sur 10 avec `03eb34a` ; la mesure de 2 heures a été épargnée) ; l'ordre dépend de l'énumération des processus. Comme R15 interdit de retenir une usurpation, seule une règle d'exception nommant ce genre peut la faire taire. Code du lot 1 (catalogue et observateur), pas une régression du lot 1c.
- **Pourquoi important** : le cas est réaliste (`pipewire-pulse` est un lien vers `pipewire` sur toutes les Ubuntu depuis la 22.10) et l'effet est le pire bruit pour ce lot : une alerte Critique qui demande une analyse antivirus, dès la toute première collecte (`catalog_check` tourne aussi sur le premier inventaire), qui par construction (R15) passe outre la période de grâce, le plafond et la suspension, sans liste blanche pour la faire taire (F10 est ⬜). Une fausse alarme de sécurité au premier lancement apprend à l'utilisateur à ignorer les alertes d'usurpation, ce qui affaiblit R15 lui-même. Elle se produit au plus une fois par base (le chemin est ensuite connu), c'est pourquoi elle ne casse pas B1.
- **Suite FU-N7-02** : accepter, pour une entrée du catalogue, la cible résolue de ses chemins attendus quand c'est un lien (ou comparer avec le nom du lien par lequel le processus a été lancé). Test d'abord (rouge avant la correction) : `multicall_link_is_not_impersonation` : avec `/usr/bin/pipewire-pulse` lien vers `/usr/bin/pipewire`, inscrire un processus `pipewire-pulse` dont l'exécutable se lit `/usr/bin/pipewire` **avant** tout processus `pipewire`, et vérifier qu'aucune usurpation n'est renvoyée. **FU-N7-02 doit être livrée avant toute publication ou étiquette de version.**

### N7-03 (mineur) Un état stocké énorme est lu en entier avant d'être refusé

- **Où** : `col/notify.rs` (`load_from`, `restore` : le contrôle des 64 Kio vient après la lecture de la valeur par `meta_get`).
- **Quoi** : une valeur `notify_state` de 8 Mio est chargée en mémoire, puis refusée : RSS de 18,5 Mo à 15 s contre 10,6 Mo (tentative A5). Une fois par démarrage, sans croissance dans le temps ; la valeur reste aussi dans la table. Seul l'utilisateur (ou un programme lancé sous son compte) peut écrire cette table.
- **Suite FU-N7-03** : refuser par `length(value)` en SQL avant la lecture, et écraser (ou supprimer) une valeur ignorée. Test d'abord : `oversized_notify_state_is_not_loaded`.

### N7-04 (mineur, processus) Fichiers hors du tableau des vagues ; S1 fusionné par N5

- **Quoi** : section 8, « Fichiers par vague ». Aucun conflit n'en a résulté (fusions successives, chacune après une relecture neuve et une porte verte).
- **Suite** : processus ; le relecteur de chaque tâche compare `git diff --name-only` avec sa ligne, et une tâche n'est fusionnée que depuis sa propre branche.

### N7-05 (mineur, processus) Deux manques dans la preuve du rouge

- **Quoi** : `security_digest_is_sent_during_grace` a été ajouté dans le même commit que sa correction (`c62d84b`), son état rouge n'est donc pas consigné ; les commits `test:` de N2 et de N4 qui ont retiré les `ignore` des budgets ne portent aucun chiffre. Les tests eux-mêmes sont justes et verts.
- **Suite** : processus ; aucun code.

### N7-06 (mineur) La table des sorties rapides est bornée par le temps, pas par le nombre

- **Où** : `core/analyzer.rs` (`short_exits`, de clé nom, exécutable et rôle du parent depuis N3 ; purgée après `crash_loop_window_secs`, 120 s).
- **Quoi** : sous une inondation de programmes éphémères distincts, la table garde toutes les sorties des 120 dernières secondes : dans la tentative A6 (5 000 nouveaux programmes toutes les 5 s), l'analyseur occupait environ 50 Mo de plus que l'historique seul avant de se stabiliser, au bout de 120 s de sorties (la fenêtre de la table). Les épisodes restent à 4 096. Une telle inondation dépasse déjà le budget mémoire du collecteur par la table des processus (Z1, tentative 3').
- **Suite FU-N7-06** : plafonner la table (par exemple 4 096 clés, les plus anciennes abandonnées et comptées). Test d'abord : `quick_exit_table_is_bounded_under_flood`.

### N7-07 (mineur) Lente dérive mémoire du collecteur sur deux heures

- **Où** : le processus collecteur (non localisé).
- **Quoi** : pendant la mesure de 2 heures (réglages par défaut, **aucune interface connectée**), la RSS valait 14,4 Mo à 10 minutes, 15,5 Mo à 1 heure et 16,4 Mo à 2 heures : +0,9 Mo par heure, régulièrement, pendant la deuxième heure, calme. Si la croissance reste linéaire, le budget de 25 Mo serait franchi au bout d'environ 10 heures de plus (une extrapolation à partir de deux points). Cela sous-estime le cas réel : Z1 a mesuré une croissance du collecteur d'environ 0,2 Mo/min seul et d'environ 1,2 Mo/min avec une interface abonnée (24 Mo après 10 minutes), et le collecteur de l'utilisateur (version du lot 1, 1 jour 14 heures avec son interface) à **49 Mo** (`security/2026-lot1b.fr.md`, section 9, mesure A/B). L'A/B de 10 minutes ne permet pas de dire si elle est antérieure au lot 1c (les deux versions croissent de la même façon pendant leurs 10 premières minutes) ; les tables bornées du lot 1c se stabilisent dans la tentative A6. Pas une régression du lot 1c. Rapportée, pas corrigée, sous le **point ouvert 11** (Z1, [`security/2026-lot1b.fr.md`](../security/2026-lot1b.fr.md), section 9), comme décidé.
- **Suite FU-N7-07** : mesurer d'abord : un long A/B (8 heures ou plus, `baea048` contre `lot1`, côte à côte sur la même machine) avec la RSS toutes les 10 minutes ; puis un profil du tas de la version qui dérive ; recommencer avec une interface connectée.

### Risques résiduels avant une publication

- **FU-N7-02** (bloquant pour une publication) : une fausse bulle d'usurpation Critique peut être la première chose que voit un nouvel utilisateur d'Ubuntu.
- **Point ouvert 11** (mémoire du collecteur, N7-07 et Z1) : 49 Mo constatés sur la machine de l'utilisateur pour un budget de 25 Mo.

### Remarques qui ne sont pas des constats

- Les lignes d'une heure calme sur cette machine viennent toutes de `postgres`, dont l'exécutable est illisible (section 4) : environ 7 lignes Attention par heure, dans B2, par construction (R17).

- Le délai de 15 minutes par programme utilise le **nom** du programme (`delay_key`), comme le dit F20 (« délai persistant par programme ») : une anomalie Critique d'un autre binaire du même nom dans ces 15 minutes va au compteur « cooldown », listée mais sans bulle propre. Les usurpations échappent au délai.
- Le budget CPU du collecteur (< 0,5 %) et les budgets de l'interface restent dépassés, comme décidé (T25, Z1) ; non mesurés ici pour l'interface (session verrouillée).
