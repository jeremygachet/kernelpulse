# KernelPulse — Tableau de suivi du lot 1

Vue humaine de l'avancement du lot 1, tenue à la main dans ce seul fichier, suivi par git. Le contrôleur d'exécution (superpowers:subagent-driven-development : un agent neuf par tâche dans son worktree `lot1/Txx-…`, relu par un agent neuf avant la tâche suivante, TDD strict, fusion `--no-ff` dans `lot1`, push de `lot1` et `lot1/*` uniquement, jamais `master`) met ce tableau à jour ; son registre interne `.superpowers/sdd/…/progress.md` reste sa carte de reprise.

Plan : [lot 1](plans/2026-12-06-lot1.md)

Dernière mise à jour : 2026-12-12

## Synthèse

| Statut | Nombre |
|---|---|
| Backlog | 1 |
| Prêt | 1 |
| En cours (agent) | 0 |
| En revue (agent neuf) | 0 |
| Fusionné | 36 |
| Bloqué | 0 |
| Abandonné | 0 |

**Fusionné : 36 / 38**

## Statuts

| Statut | Sens |
|---|---|
| Backlog | Pas encore démarrable : au moins une dépendance n'est pas Fusionnée. |
| Prêt | Toutes les dépendances sont Fusionnées et toutes les vagues précédentes sont terminées ; peut être lancée. |
| En cours (agent) | Un agent neuf l'implémente dans son worktree (branche `lot1/Txx-…`). |
| En revue (agent neuf) | Implémentation terminée ; un agent neuf relit (spec, qualité, preuve TDD). |
| Fusionné | Relue, `cargo xtask check` vert (manuel avant T02), fusionnée `--no-ff` dans `lot1`. |
| Bloqué | Arrêtée, raison obligatoire dans Note. |
| Abandonné | Retirée du lot, raison dans Note. |

Règle d'origine (remplacée le 2026-12-11, voir Journal) : une tâche passe de Backlog à Prêt uniquement quand (a) toutes les tâches dont elle dépend sont Fusionnées **et** (b) toutes les tâches des vagues précédentes (ordre du plan) sont Fusionnées ou Abandonnées, car le plan ne démarre une vague qu'une fois la précédente fusionnée. Une dépendance Abandonnée ne débloque rien d'elle-même : elle compte comme satisfaite seulement si sa Note dit « sans impact aval » ; sinon Jeremy ajuste la colonne Dépend de des tâches concernées, et le changement est inscrit au Journal.

**Règle en vigueur depuis le 2026-12-11 (demande de Jeremy : optimiser au maximum le temps de développement) :** ordonnancement par dépendances, sans barrière de vague. Une tâche passe à Prêt dès que toutes les tâches de sa colonne Dépend de sont Fusionnées. La colonne Dépend de réunit les dépendances de données du plan, l'ordre imposé par les fichiers partagés (« après Txx ») et quelques arêtes de sécurité (T28, T30 et T13 après T02b ; T10 après T05). T32 dépend seulement de T01 et T02 ; T23 et T24 attendent toutes les autres tâches. Les vagues restent comme regroupement de lecture.

## Vague 0

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T00 | Code du prototype en anglais | Sonnet low | S | — | Fusionné | lot1-T00-english-code | 4783fa9..7ca3a6d | 2026-12-11 19:29 | |
| T00b | Documentation bilingue | Haiku medium | S | — | Fusionné | lot1-T00b-bilingual-docs | 4783fa9..091a951 | 2026-12-11 19:24 | Parallèle à T00 |
| T00c | Réparer les écrans + harnais de test GUI | Sonnet high | M | T00 | Fusionné | lot1-T00c-fix-screens | 5cad8c5..1797300 | 2026-12-11 19:40 | |

## Vague 0.5

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T01 | Workspace en crates, contrats partagés, squelette complet | Sonnet high | L | T00, T00b, T00c | Fusionné | lot1-T01-workspace | c5796d5..5ddc2db | 2026-12-11 20:29 | Seul T01 édite le `Cargo.toml` racine |
| T02 | Porte qualité locale `cargo xtask check` | Sonnet medium | M | T01 | Fusionné | lot1-T02-quality-gate | c97cdbf..9e6c779 | 2026-12-11 21:53 | |
| T03 | Banc de mesure des ressources | Sonnet medium | M | T01 | Fusionné | lot1-T03-bench | c97cdbf..fb29c6f | 2026-12-11 22:00 | |
| T00d | Thème et charte graphique | Sonnet medium | M | T01 | Fusionné | lot1-T00d-theme | c97cdbf..1d144d3 | 2026-12-11 22:05 | |

## Vague 1a

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T04 | Collecteur sans interface | Sonnet high | L | T01 | Fusionné | lot1-T04-collector | c97cdbf..eaf79f6 | 2026-12-11 22:02 | |
| T05 | Moteur de rétention (schéma v2, agrégation, purge, plafond) | Sonnet high | L | T01 | Fusionné | lot1-T05-retention-engine | c97cdbf..6e7aa7a | 2026-12-11 22:17 | |
| T07 | Diagnostic : inventaire et activité | Sonnet high | L | T01 | Fusionné | lot1-T07-diag | c97cdbf..896342a | 2026-12-11 21:49 | |
| T08 | Fournisseurs HTTP : Claude API (ureq) et Gemini API | Sonnet medium | M | T01 | Fusionné | lot1-T08-http-providers | c97cdbf..fc06162 | 2026-12-11 21:51 | |
| T09 | Fournisseur Claude Code CLI | Sonnet medium | M | T01 | Fusionné | lot1-T09-claude-cli | c97cdbf..a8a2e04 | 2026-12-11 22:26 | |

## Vague 1b

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T02b | Interface bilingue français / anglais | Sonnet medium | M | T00d, T07 | Fusionné | lot1-T02b-i18n | 359ee04..e6121b7 | 2026-12-11 22:44 | |
| T06 | Préréglages et estimation de taille | Sonnet low | S | T01 | Fusionné | lot1-T06-presets | c97cdbf..6e837bf | 2026-12-11 21:50 | |
| T10 | Clés dans le trousseau, choix du fournisseur | Sonnet medium | M | T08, T09, T05 | Fusionné | lot1-T10-keys | a11e740..be71b3f | 2026-12-11 22:46 | |
| T11 | Démarrage avec la session (sûr) | Sonnet medium | M | T04 | Fusionné | lot1-T11-autostart | 240e7ae..5f046f3 | 2026-12-11 22:24 | |
| T12 | Guide de compilation locale | Haiku low | S | T01 | Fusionné | lot1-T12-build-guide | 4b2f388..9b2dd75 | 2026-12-12 05:58 | |

## Vague 2

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T13 | IPC collecteur ↔ interface | Sonnet high | L | T04, T05, T11, T02b | Fusionné | lot1-T13-ipc | 46a6e89..36b107d | 2026-12-12 00:31 | |
| T14 | Interface : réglages de rétention | Sonnet medium | M | T05, T06, T02b | Fusionné | lot1-T14-retention-ui | 46a6e89..7fc5aa3 | 2026-12-11 23:05 | |
| T18 | Capacités et utilisateur courant | Sonnet medium | M | T07 | Fusionné | lot1-T18-capabilities | 645700c..3564b38 | 2026-12-11 22:11 | |
| T28 | Identification conviviale des applications (M2) | Sonnet high | L | T00d, T02b | Fusionné | lot1-T28-identity | 46a6e89..6b39925 | 2026-12-11 23:28 | |

## Vague 2b

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T15 | Interface : onglet Diagnostic | Sonnet medium | M | T07, T13, T18, T10, T05, T04 | Fusionné | lot1-T15-diagnostic-ui | a84e36c..cd25684 | 2026-12-12 01:08 | |
| T16 | Interface : réglages IA et défense contre l'injection de prompt | Sonnet high | M | T02b, T08, T09, T10, T14 | Fusionné | lot1-T16-ai-ui | 48df8a1..ebbb36b | 2026-12-12 00:14 | |
| T17 | Optimisation de l'interface | Sonnet high | M | T03, T13 | Fusionné | lot1-T17-ui-perf | a84e36c..10cfdde | 2026-12-12 01:48 | |

## Vague 3

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T19 | Liste blanche des anomalies (liée au binaire) | Sonnet medium | M | T02b, T28 | Fusionné | lot1-T19-allowlist | 5cbbb19..3e2dd71 | 2026-12-12 00:00 | |
| T20 | Notifications bureau | Sonnet low | S | T04, T13, T11 | Fusionné | lot1-T20-notifications | a84e36c..1bdd4c3 | 2026-12-12 00:53 | |
| T21 | Colonnes configurables et état mémorisé | Sonnet medium | M | T17, T02b | Fusionné | lot1-T21-columns | 002d6ac..5546ea9 | 2026-12-12 02:04 | |
| T30 | Ligne de temps interactive (M3) | Sonnet medium | M | T05, T07, T28, T02b | Fusionné | lot1-T30-timeline | 5cbbb19..cfc02d0 | 2026-12-11 23:57 | |

## Vague 3b

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T22b | Actions sur les processus depuis l'interface (terminer, tuer, arbre, groupe) | Sonnet high | M | T21, T18, T19 | Fusionné | lot1-T22b-process-actions | d11aeab..5ef5539 | 2026-12-12 02:41 | |
| T29 | Alerte « nouvelle application » (M4) | Sonnet medium | M | T04, T05, T19, T20, T28 | Fusionné | lot1-T29-new-app-alert | ee20a79..a004c54 | 2026-12-12 01:16 | |

## Vague 3c

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T22 | Regroupement par programme | Sonnet medium | M | T22b, T21 | Fusionné | lot1-T22-grouping | b8bfc60..2d65d6e | 2026-12-12 03:02 | Le plan : « après T21 et T22b » (même fichier de table) ; la ligne de données ne cite que T22b, union retenue |
| T31 | Mode simple et bascule Simple / Avancé (M1) | Sonnet medium | L | T28, T22b, T30, T19, T29, T00d, T02b | Fusionné | lot1-T31-simple-mode | b8bfc60..177e714 | 2026-12-12 03:15 | L'en-tête cite T22b, T29, T30 ; union avec la ligne de données. T21 (`ui/mod.rs`) couverte via T22b |

## Vague 4a

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T32 | Publication et chaîne d'approvisionnement | Sonnet low | M | T01, T02 | Fusionné | lot1-T32-supply-chain | 8b52e99..1b2ee4c | 2026-12-11 22:21 | Lancée tôt (ordonnancement par dépendances) |

## Vague 4b

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T23 | Revue de sécurité | Sonnet high | M | toutes les tâches T01–T32 | Fusionné | lot1-T23-security-review | 43f84f4..aafd859 | 2026-12-12 07:34 | Parallèle à T24 |
| T24 | Revue globale de la branche | Sonnet high | M | toutes les tâches T01–T32 | Fusionné | — | — | 2026-12-12 10:43 | Rapport de revue globale ; constats F02–F17 corrigés par les branches lot1-fu-* (F01 budgets → T25) |

## Vague 4c

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| T25 | Mesures finales Linux | Sonnet low | S | T23, T24 | Fusionné | lot1-T25-linux-measurements | 4fc3cf2..8ed7f7b | 2026-12-12 11:54 | Mesures faites : budgets NON tenus (collecteur CPU 1,85 %, écritures 587 Mo/j ; interface 5,4 % CPU, 115 Mo et croissant) |
| T26 | Validation manuelle (vous) | Manuel (Jeremy) | — | T25 | Prêt | — | — | 2026-12-12 11:54 | Pas de taille dans le plan ; porte de publication Windows |
| T27 | Publication GitHub | Haiku low | S | T26, T32 | Backlog | — | — | — | Exige aussi le feu vert explicite de Jeremy dans le chat |

## Procédure de mise à jour

Seul le contrôleur édite ce fichier, dans son extrait de `lot1`, jamais dans un worktree de tâche (les agents de tâche et de relecture n'y touchent pas : sinon conflits de fusion) et jamais sur `master`. Avant de créer `lot1`, commiter ce fichier sur `master` (`chore(board): initial board`), puis créer `lot1` à partir de là.

À chaque transition d'une tâche :

1. Éditer la ligne de la tâche : Statut, Branche (`lot1/Txx-…`), Commits (`base7..head7` de la branche de tâche ; le hash de fusion va dans le Journal), Mis à jour (`AAAA-MM-JJ HH:MM Europe/Paris`). T26 (manuelle) est déplacée par le contrôleur après validation de Jeremy dans le chat.
2. Recompter la synthèse (nombres par statut et « Fusionné : n / 38 ») et la date de dernière mise à jour ; contrôler chaque nombre avec `grep -c '^| T.* | <Statut> |' BOARD.md` (les 7 statuts, total 38).
3. Ajouter une ligne au Journal : `- AAAA-MM-JJ HH:MM — Txx : ancien → nouveau statut (raison ou hash de fusion)`.
4. Quand une tâche devient Fusionné : passer de Backlog à Prêt chaque tâche qui remplit la règle de la section Statuts (dépendances Fusionnées et vagues précédentes terminées).
5. Commiter chaque transition sur `lot1` (`chore(board): Txx <nouveau statut>`) ; ne pousser `lot1` qu'avec la fusion (commit `chore(board): Txx fusionnée` juste après la fusion `--no-ff`). Jamais `master`.
6. Bloqué exige une raison dans Note ; il se lève (retour à Prêt ou En cours) une fois la cause résolue, avec une ligne de Journal. Tout passage à Abandonné ou Bloqué est inscrit au Journal. Ne jamais supprimer de ligne (utiliser Abandonné).

## Journal

Le plus récent en dernier.

- 2026-12-11 — tableau créé localement, état initial.
- 2026-12-11 19:09 — T00 : Prêt → En cours (agent) (lancement vague 0)
- 2026-12-11 19:09 — T00b : Prêt → En cours (agent) (lancement vague 0)
- 2026-12-11 19:17 — T00b : En cours (agent) → En revue (agent neuf)
- 2026-12-11 19:21 — T00 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 19:24 — T00b : En revue (agent neuf) → Fusionné (fusion 9931b52)
- 2026-12-11 19:29 — T00 : En revue (agent neuf) → Fusionné (fusion db79746)
- 2026-12-11 19:29 — T00c : Backlog → En cours (agent)
- 2026-12-11 19:38 — T00c : En cours (agent) → En revue (agent neuf)
- 2026-12-11 19:40 — T00c : En revue (agent neuf) → Fusionné (fusion 6ecaca6)
- 2026-12-11 19:40 — T01 : Backlog → Prêt (ordonnancement par dépendances adopté à la demande de Jeremy ; colonne Dépend de mise à jour ; T00, T00b, T00c fusionnées)
- 2026-12-11 19:41 — T01 : Prêt → En cours (agent)
- 2026-12-11 19:47 — T01 : En cours (agent) → Prêt (workflow arrêté puis relancé ; à la demande de Jeremy, T01, T05, T13, T23 et T24 passent d'Opus high à Sonnet high (relecteurs Sonnet high))
- 2026-12-11 19:48 — T01 : Prêt → En cours (agent)
- 2026-12-11 20:14 — T01 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 20:29 — T01 : En revue (agent neuf) → Fusionné (fusion 4322164)
- 2026-12-11 20:29 — T02 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 20:29 — T03 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 20:29 — T00d : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 20:29 — T04 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 20:29 — T05 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 20:29 — T07 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 20:29 — T08 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 20:29 — T09 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 20:29 — T06 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 20:29 — T12 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 21:28 — T04 : Prêt → En cours (agent)
- 2026-12-11 21:34 — T07 : Prêt → En cours (agent)
- 2026-12-11 21:39 — T00d : Prêt → En cours (agent)
- 2026-12-11 21:41 — T05 : Prêt → En cours (agent)
- 2026-12-11 21:42 — T02 : Prêt → En cours (agent)
- 2026-12-11 21:44 — T03 : Prêt → En cours (agent)
- 2026-12-11 21:46 — T08 : Prêt → En cours (agent)
- 2026-12-11 21:47 — T09 : Prêt → En cours (agent)
- 2026-12-11 21:47 — T06 : Prêt → En cours (agent)
- 2026-12-11 21:47 — T12 : Prêt → En cours (agent)
- 2026-12-11 21:47 — T03 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:47 — T02 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:47 — T05 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:47 — T07 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:47 — T06 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:47 — T08 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:47 — T00d : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:49 — T07 : En revue (agent neuf) → Fusionné (fusion 2061bdd)
- 2026-12-11 21:49 — T18 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 21:50 — T06 : En revue (agent neuf) → Fusionné (fusion ea25982)
- 2026-12-11 21:50 — T12 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:50 — T09 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:50 — T04 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 21:51 — T08 : En revue (agent neuf) → Fusionné (fusion adcbd2f)
- 2026-12-11 21:53 — T02 : En revue (agent neuf) → Fusionné (fusion 72f7b0e)
- 2026-12-11 21:53 — T32 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 22:00 — T03 : En revue (agent neuf) → Fusionné (fusion 645700c)
- 2026-12-11 22:02 — T04 : En revue (agent neuf) → Fusionné (fusion 121cc23)
- 2026-12-11 22:02 — T11 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 22:03 — T18 : Prêt → En cours (agent)
- 2026-12-11 22:05 — T00d : En revue (agent neuf) → Fusionné (fusion 87fc3ae)
- 2026-12-11 22:05 — T02b : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 22:07 — T32 : Prêt → En cours (agent)
- 2026-12-11 22:07 — T18 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 22:11 — T18 : En revue (agent neuf) → Fusionné (fusion 1c8b250)
- 2026-12-11 22:11 — T11 : Prêt → En cours (agent)
- 2026-12-11 22:17 — T05 : En revue (agent neuf) → Fusionné (fusion 9b8c0d2)
- 2026-12-11 22:17 — T02b : Prêt → En cours (agent)
- 2026-12-11 22:17 — T32 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 22:21 — T32 : En revue (agent neuf) → Fusionné (fusion faf865a)
- 2026-12-11 22:21 — T11 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 22:24 — T11 : En revue (agent neuf) → Fusionné (fusion 40e3483)
- 2026-12-11 22:26 — T09 : En revue (agent neuf) → Fusionné (fusion e372c8f)
- 2026-12-11 22:26 — T10 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 22:26 — T10 : Prêt → En cours (agent)
- 2026-12-11 22:37 — T02b : En cours (agent) → En revue (agent neuf)
- 2026-12-11 22:38 — T10 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 22:44 — T02b : En revue (agent neuf) → Fusionné (fusion 367a3fb)
- 2026-12-11 22:44 — T13 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 22:44 — T14 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 22:44 — T28 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 22:44 — T28 : Prêt → En cours (agent)
- 2026-12-11 22:44 — T13 : Prêt → En cours (agent)
- 2026-12-11 22:44 — T14 : Prêt → En cours (agent)
- 2026-12-11 22:46 — T10 : En revue (agent neuf) → Fusionné (fusion d9b12d0)
- 2026-12-11 23:03 — T14 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 23:05 — T14 : En revue (agent neuf) → Fusionné (fusion 94027b8)
- 2026-12-11 23:05 — T16 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 23:05 — T16 : Prêt → En cours (agent)
- 2026-12-11 23:13 — T28 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 23:28 — T28 : En revue (agent neuf) → Fusionné (fusion 505df17)
- 2026-12-11 23:28 — T19 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 23:28 — T30 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-11 23:28 — T19 : Prêt → En cours (agent)
- 2026-12-11 23:28 — T30 : Prêt → En cours (agent)
- 2026-12-11 23:41 — T16 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 23:49 — T13 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 23:54 — T30 : En cours (agent) → En revue (agent neuf)
- 2026-12-11 23:57 — T30 : En revue (agent neuf) → Fusionné (fusion 747b272)
- 2026-12-11 23:57 — T19 : En cours (agent) → En revue (agent neuf)
- 2026-12-12 00:00 — T19 : En revue (agent neuf) → Fusionné (fusion 8481512)
- 2026-12-12 00:14 — T16 : En revue (agent neuf) → Fusionné (fusion 8fbbd96)
- 2026-12-12 00:31 — T13 : En revue (agent neuf) → Fusionné (fusion c7b8e9e)
- 2026-12-12 00:31 — T15 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 00:31 — T17 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 00:31 — T20 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 00:32 — T15 : Prêt → En cours (agent)
- 2026-12-12 00:32 — T17 : Prêt → En cours (agent)
- 2026-12-12 00:32 — T20 : Prêt → En cours (agent)
- 2026-12-12 00:49 — T20 : En cours (agent) → En revue (agent neuf)
- 2026-12-12 00:53 — T20 : En revue (agent neuf) → Fusionné (fusion 7296175)
- 2026-12-12 00:53 — T29 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 00:53 — T29 : Prêt → En cours (agent)
- 2026-12-12 01:05 — T15 : En cours (agent) → En revue (agent neuf)
- 2026-12-12 01:08 — T15 : En revue (agent neuf) → Fusionné (fusion ac30a8f)
- 2026-12-12 01:10 — T29 : En cours (agent) → En revue (agent neuf)
- 2026-12-12 01:16 — T29 : En revue (agent neuf) → Fusionné (fusion d226732)
- 2026-12-12 01:39 — T17 : En cours (agent) → En revue (agent neuf)
- 2026-12-12 01:48 — T17 : En revue (agent neuf) → Fusionné (fusion 9d8019a)
- 2026-12-12 01:48 — T21 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 01:48 — T21 : Prêt → En cours (agent)
- 2026-12-12 02:01 — T21 : En cours (agent) → En revue (agent neuf)
- 2026-12-12 02:04 — T21 : En revue (agent neuf) → Fusionné (fusion 68781fc)
- 2026-12-12 02:04 — T22b : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 02:04 — T22b : Prêt → En cours (agent)
- 2026-12-12 02:33 — T22b : En cours (agent) → En revue (agent neuf)
- 2026-12-12 02:41 — T22b : En revue (agent neuf) → Fusionné (fusion d3f4a55)
- 2026-12-12 02:41 — T22 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 02:41 — T31 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 02:41 — T22 : Prêt → En cours (agent)
- 2026-12-12 02:41 — T31 : Prêt → En cours (agent)
- 2026-12-12 02:58 — T22 : En cours (agent) → En revue (agent neuf)
- 2026-12-12 03:02 — T22 : En revue (agent neuf) → Fusionné (fusion 090f161)
- 2026-12-12 03:07 — T31 : En cours (agent) → En revue (agent neuf)
- 2026-12-12 03:15 — T31 : En revue (agent neuf) → Fusionné (fusion 21c2a9a)
- 2026-12-12 05:58 — T12 : En revue (agent neuf) → Fusionné (fusion e7f63e3)
- 2026-12-12 05:58 — T23 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 05:58 — T24 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 07:34 — T23 : Prêt → Fusionné (fusion 1752eec)
- 2026-12-12 10:43 — T24 : Prêt → Fusionné (revue globale livrée, correctifs fusionnés jusqu'à f3639a6)
- 2026-12-12 10:43 — T25 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-12 11:54 — T25 : Prêt → Fusionné (fusion 65becb1 — budgets non tenus, arrêt pour décision produit)
- 2026-12-12 11:54 — T26 : Backlog → Prêt (dépendances fusionnées)
