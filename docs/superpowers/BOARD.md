# KernelPulse — Tableau de suivi (lots 1, 1b, 1c, 2, 3 et 3b)

Vue humaine de l'avancement du lot 1, du lot 1b et du lot 1c (sections « Lot 1b » et « Lot 1c » plus bas, synthèses et compteurs propres), tenue à la main dans ce seul fichier, suivi par git. Le contrôleur d'exécution (superpowers:subagent-driven-development : un agent neuf par tâche dans son worktree `lot1-Txx-…` (lot 1b : `lot1b-<ID>-<nom>`), relu par un agent neuf avant la tâche suivante, TDD strict, fusion `--no-ff` dans `lot1`, push de `lot1` et des branches de tâche (`lot1-Txx-…`, `lot1b-…`) uniquement, jamais `master`) met ce tableau à jour ; son registre interne `.superpowers/sdd/…/progress.md` reste sa carte de reprise.

Plans : [lot 1](plans/2026-12-06-lot1.md) · [lot 1b](plans/2026-12-13-lot1b.md) · [lot 1c](plans/2026-12-13-lot1c.md) · [lot 2](plans/2026-12-18-lot2.md) · [lot 3](plans/2026-12-19-lot3.md) · [lot 3b](plans/2026-12-22-lot3b.md)

Dernière mise à jour : 2026-12-22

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

## Lot 1b

Plan : [lot 1b](plans/2026-12-13-lot1b.md). Le lot 1b (15 tâches : 5 S + 10 M) corrige le budget d'écriture disque dépassé par les mesures T25 (587 Mo/jour pour un budget de 50, soit environ x12) en groupant les écritures du collecteur (délai paramétrable), et ajoute des aides d'utilisation et une visite guidée au premier lancement. Préfixes : **W** = écritures groupées ; **U** = aides d'utilisation ; **G** = visite guidée ; **Z** = revue. Synthèse, compteurs et statuts du lot 1b sont propres à cette section : ceux du lot 1 (Synthèse ci-dessus, 36 / 38) ne changent pas.

### Synthèse du lot 1b

| Statut | Nombre |
|---|---|
| Backlog | 0 |
| Prêt | 0 |
| En cours (agent) | 0 |
| En revue (agent neuf) | 0 |
| Fusionné | 16 |
| Bloqué | 0 |
| Abandonné | 0 |

**Fusionné : 16 / 16**

### Règles du lot 1b

Mêmes statuts et même procédure de mise à jour que le lot 1 (voir « Statuts » et « Procédure de mise à jour »). Règle d'ordonnancement : une tâche passe à Prêt dès que toutes les tâches de sa colonne Dépend de sont Fusionnées ; les vagues B1 à B6 ne sont qu'un regroupement de lecture. La colonne Dépend de réunit les dépendances de données et l'ordre imposé par les fichiers partagés (« après Xn »). Agent neuf par tâche, relecteur neuf avant la suivante : Sonnet medium (Opus medium pour W4, W5 et Z1) ; le modèle Fable n'est pas utilisé. TDD strict (commit `test:` rouge avant `feat:`), fusion `--no-ff` dans `lot1`, push de `lot1` et des branches `lot1b-*` uniquement, jamais `master`, aucune CI. La colonne Branche donne le nom suggéré, même convention que `lot1-Txx-…` ; le hash de fusion va dans le Journal. Tailles : S < 1 h d'agent, M ≈ 1-3 h.

Parallélisme : B1 = 4 tâches (3 agents d'abord : W1, W3, U1 ; W2 dès que W1 est fusionnée) ; B2 = 5 (4 agents d'abord ; U4 dès que U2 et U3 sont fusionnées) ; B3 = 2 (G2 dès que G1 est fusionnée ; W5 attend W4, U4 et G2) ; B4 = 1 ; B5 = 2 (W6 en parallèle de G3 ; U5 après G3 et W6) ; B6 = 1. Chemin critique : U1 → U2 → U4 → W5 → G3 → U5 → Z1 ; chaîne presque aussi longue : W1 → W2 → W4 → W5 (W3 en parallèle de W1 → W2).

Écarts par rapport au brief du lot 1b (détail dans la « Note de cohérence » du plan) : arête W1 → W2 (type `Batch`), donc **3 tâches Prêtes au départ (W1, W3, U1) et 12 en Backlog** au lieu de 4 et 11 ; U4 après U2 et U3 ; W5 après U4 et G2 ; U5 après W6 ; maintenance périodique à `max(600 s, délai d'écriture)`.

Points ouverts pour Jeremy (détail dans le plan) :

1. Les trois autres budgets dépassés (CPU du collecteur 1,85 % ; CPU 5,4 % et mémoire 115 Mo de l'interface, avec fuite probable) ne font pas partie du lot 1b : décision « optimiser ou relever les budgets » toujours en attente ; recommandation = optimiser, en commençant par la fuite mémoire.
2. T26 (validation Windows) et T27 (publication) doivent-elles attendre le lot 1b ? Recommandation : oui pour T26 (budgets Windows, visite guidée et vidage à la fermeture de session à valider sur la version finale) ; T27 reste derrière T26 et le feu vert de Jeremy. Les dépendances de T26 et T27 ne changent pas sans son accord.

### Vague B1

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| W1 | Tampon d'écriture `WriteBuffer` (pur, sans E/S) | Sonnet medium | S | — | Fusionné | lot1b-W1-write-buffer | 41d3637..308198f | 2026-12-13 13:04 | Tests inline ; fichiers : `core/history/buffer.rs`, une ligne dans `core/history/mod.rs` ; renvoie `BufferStatus` (`PendingInfo` est construit par W4, car produit par W3) ; plafond en lignes internes, seuil de vidage à 80 % |
| W2 | Écriture par lots atomique `Store::write_batch` + checkpoint WAL passif | Sonnet high | S | W1 | Fusionné | lot1b-W2-write-batch | 998d8b5..bcbaae5 | 2026-12-13 13:46 | Après W1 (type `Batch`) ; une seule transaction, tout ou rien ; fichiers : `core/history/store.rs`, `store/persist.rs`, `Cargo.toml` du crate core (`test-util` + `rusqlite/hooks`) |
| W3 | Réglages du délai d'écriture + section d'interface « Écriture sur disque » | Sonnet medium | M | — | Fusionné | lot1b-W3-flush-settings | 41d3637..cdf162e | 2026-12-13 13:00 | Défaut 300 s, bornes 30 à 3 600 ; trait `WriteControl` (porté par `RetentionUi` : `ui/mod.rs` non touché) ; `config.rs` (dont `KERNELPULSE_CONFIG_DIR`), `retention.rs`, `ipc/mod.rs`, vues Rétention et Réglages |
| U1 | Aide : catalogue, icône « ? », panneau Aide (F1), table unique des raccourcis, menu Aide | Sonnet medium | M | — | Fusionné | lot1b-U1-help-foundation | 41d3637..15185a6 | 2026-12-13 13:25 | Seul à éditer `gui/i18n/mod.rs`, les `mod.rs` des catalogues et `gui/ui/icons.rs` ; `HelpTopic` imbriqué (un fichier par tâche suivante, créés vides) ; catalogues `help_*` et `tour` déclarés |

### Vague B2

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| W4 | Collecteur : tampon, déclencheurs, vidage à l'arrêt | Opus high | M | W1, W2, W3 | Fusionné | lot1b-W4-collector-flush | b65e3fa..03df6be | 2026-12-13 15:52 | Relecteur Opus medium ; vidage à la fermeture de session Windows vérifiable seulement sur PC Windows (checklist T26, ajoutée par G3) ; seul bloc `unsafe` du lot, commenté `// SAFETY:` |
| U2 | Aide contextuelle de la vue avancée (colonnes, détail, problèmes, diagnostic) | Sonnet medium | M | U1 | Fusionné | lot1b-U2-help-advanced | 33fbd9a..7f6f5ff | 2026-12-13 14:09 | Seuils d'aide lus dans les constantes de l'analyseur |
| U3 | Aide contextuelle des réglages (rétention, écritures, IA, collecteur, apparence) | Sonnet medium | M | U1, W3 | Fusionné | lot1b-U3-help-settings | 33fbd9a..c0668c0 | 2026-12-13 14:03 | `retention_view.rs` et `settings_view.rs` après W3 |
| U4 | Aide du mode simple, états vides et messages d'erreur avec issue | Sonnet medium | M | U1, U2, U3 | Fusionné | lot1b-U4-help-simple | 9346656..6f32912 | 2026-12-13 15:00 | Après U2 et U3 (`problems_view`, `diagnostic_view`, `ai_view`) ; fournit `help::next_step` ; chaque état vide et chaque erreur dit quoi faire ensuite |
| G1 | Visite guidée : modèle d'état pur + réglage mémorisé | Sonnet medium | S | W3, U1 | Fusionné | lot1b-G1-tour-model | 33fbd9a..247a2a7 | 2026-12-13 14:56 | `config.rs` après W3 (`TutorialState`) ; `ui/tour/mod.rs` (posé par U1) ; `ui/mod.rs` non touché |

### Vague B3

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| W5 | IPC : lignes en attente + « Écrire maintenant » + courbes d'historique prolongées | Opus high | M | W4, U1, U4, G2 | Fusionné | lot1b-W5-ipc-pending-fix1 | 3c55b67..beab60b | 2026-12-13 16:45 | Relecteur Opus medium ; `PROTO_VERSION` 1 → 2 (refus strict, bandeau de version) ; fichiers IPC après W3 et W4 ; consomme U1 et `help::next_step` (U4) ; `ui/mod.rs` après G2 |
| G2 | Visite guidée : surcouche, ancres, clavier, accessibilité | Sonnet high | M | G1, U1 | Fusionné | lot1b-G2-tour-overlay | 4268033..44a5237 | 2026-12-13 15:36 | `gui/ui/mod.rs` après U1 ; navigation entre écrans et restauration ; W5 passe après G2 |

### Vague B4

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| G3 | Visite guidée : contenu FR/EN, déroulé au premier lancement, « Revoir la visite », harnais de mesure | Sonnet medium | M | G2, U2, U3, U4, W5 | Fusionné | lot1b-G3-tour-content | daa2853..72cf4df | 2026-12-13 17:27 | Une ligne `tour_anchor(...)` dans les vues après U2, U3, U4, W5 ; ajoute les vérifications Windows à la checklist T26 (`docs/BUILD{,.fr}.md`, dont une durée de banc d'au moins trois vidages) ; gèle `tutorial` dans les réglages de test |

### Vague B5

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| W7 | Révision du schéma d'écriture (index, plafond du tampon, `known_executables`, maintenance) | Opus high | M | W4, W5 | Fusionné | lot1b-W7-write-schema | efc45cc..ad57a57 | 2026-12-13 22:21 | fusion 264b3da |
| W6 | Mesure des écritures (3 préréglages), recalibrage de l'estimation, mise à jour de la documentation | Sonnet low | S | W4, W5, W7 | Fusionné | lot1b-W6-write-measurements | fusion a5e8994 | 2026-12-14 02:19 | 410 Mo/j à 5 min (961 avant W7) ; budget révisé 50 → 520 Mo/j (>10× l'objectif initial) ; gate bench et BUILD alignés |
| U5 | Guide d'utilisation FR/EN + `--help` / `--version` des deux binaires | Sonnet low | S | G3, W4, W6 | Fusionné | lot1b-U5-user-guide | fusion fa880ae | 2026-12-14 02:53 | guide FR/EN + --help/--version (-h/-V) ; check complet vert |

### Vague B6

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| Z1 | Revue du lot 1b : sécurité, globale, non-régression des budgets | Opus high | M | toutes les autres (W1–W6, U1–U5, G1–G3) | Fusionné | lot1b-Z1-review | fusion 548ce1f | 2026-12-14 05:12 | 0 critique, 0 important, 7 mineurs + 3 mineurs de relecture (B1–B3, doc) ; A/B collecteur sans régression ; A/B interface fenêtre visible à refaire (FU-Z1-08, session verrouillée) ; gitleaks à traiter avant T27 (Z1-04) |

## Lot 1c

Plan : [lot 1c](plans/2026-12-13-lot1c.md). Le lot 1c (8 tâches : 1 S + 7 M) supprime le déluge d'alertes et de notifications constaté sur cette machine (≈ 800 nouvelles anomalies par heure, dont 98,9 % de « boucle de crash » sur des commandes ordinaires comme `sleep`, alors que l'identité d'une anomalie contenait un PID qui change à chaque cycle) et refait la liste du mode simple à la demande de Jeremy (sous-processus comptés, bouton « Tuer » sur chaque ligne). Préfixes : **N** = bruit des notifications ; **S** = mode simple. Synthèse, compteurs et statuts propres à cette section.

### Synthèse du lot 1c

| Statut | Nombre |
|---|---|
| Backlog | 0 |
| Prêt | 0 |
| En cours (agent) | 0 |
| En revue (agent neuf) | 0 |
| Fusionné | 8 |
| Bloqué | 0 |
| Abandonné | 0 |

**Fusionné : 8 / 8**

### Règles du lot 1c

Mêmes statuts, même procédure et même règle d'ordonnancement que le lot 1b (Prêt dès que toutes les dépendances sont Fusionnées ; les vagues C1 à C6 sont un regroupement de lecture). **Les dépendances sur des tâches du lot 1b (W2, W5, G1, G3, U2, U3, U4) sont de vraies dépendances de fichiers partagés** (`run.rs`, `store.rs`, `config.rs`, vues et `simple/`). **N1 et N2 ne touchent aucun fichier du lot 1b** : elles peuvent avancer dès maintenant, en parallèle de W1, W3 et U1 (N3 attend W1 : fichier `history/mod.rs`). Agent neuf par tâche, relecteur neuf avant la suivante. Budgets de bruit B1 à B4 dans le plan. Les branches de tâche `lot1c-*` suivent la même règle de push que `lot1-*` et `lot1b-*` (jamais `master`).

Points ouverts pour Jeremy (détail dans le plan) : (1) quelles notifications voyez-vous exactement ? (aucune bulle du collecteur en 25 h : zéro anomalie Critique) ; (2) politique par défaut « Équilibré » ; (3) répétition de commande sous un shell en gravité Info ; (4) regroupement des applications nouvelles d'un même dossier ; (5) ordre du lot 1c par rapport au lot 1b ; (6) bouton « Tuer » unique par ligne.

### Vague C1

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| N1 | Banc de rejeu du bruit (scénarios synthétiques, budgets B1–B4) | Sonnet medium | S | — | Fusionné | lot1c-N1-noise-replay | 41d3637..4d31ea8 | 2026-12-13 12:56 | Fichiers : `core/tests/noise_replay.rs`, `core/tests/support/noise.rs` ; budgets écrits `#[ignore = "red until N2/N3/N4"]`, retirés par leur tâche propriétaire ; démarre en parallèle du lot 1b |

### Vague C2

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| N2 | Épisodes d'anomalie et hystérésis (identité = programme + chemin, plus de PID) | Sonnet high (relecteur Opus medium) | M | N1 | Fusionné | lot1c-N2-episodes | e7222f0..a5cfc5f | 2026-12-13 13:54 | `core/analyzer.rs` ; corrige la cause racine (le PID change à chaque cycle) ; aucun changement de `config.rs` ni du format IPC |

### Vague C3

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| N3 | Précision des règles : boucle de crash, fuite, rafales d'applications nouvelles | Sonnet high | M | N2, W1 | Fusionné | lot1c-N3-rule-precision | 8a5f8bd..76f5094 | 2026-12-13 14:48 | `core/analyzer.rs`, `history/mod.rs` (`ProcSeries.ppid`, après W1), `known_exe.rs`, `crates/kernelpulse-core/data/short_lived_tools.json` ; cache borné pid → (exécutable, parent) ; exceptions liées au chemin (R17) ; usurpation jamais regroupée (R15) |
| N4 | Politique de notification du collecteur (plafond, récapitulatif, état persistant, grâce) | Sonnet high (relecteur Opus medium) | M | N2, W5 | Fusionné | lot1c-N4-notify-policy-fix1 | daa2853..c62d84b | 2026-12-13 17:37 | `col/notify.rs`, `col/run.rs` (fonction `notify`), `core/history/meta.rs` (nouveau : `meta_get` / `meta_set`) ; après W5 (lot 1b) pour `run.rs` ; alertes de sécurité de démarrage exemptées de la grâce, du plafond et de la suspension |

### Vague C4

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| N5 | Réglages de notification (préréglages, par genre, suspension) + interface | Sonnet medium | M | N4, G1, U3 | Fusionné | lot1c-N5-notify-settings-int | 91fcc55..5942b16 | 2026-12-13 18:47 | `core/config.rs` (après G1), `col/run.rs`, `settings_view.rs` (après U3) ; l'interrupteur général reste ; la suspension ne bloque pas les usurpations |
| S1 | Mode simple : une ligne par programme avec ses sous-processus + bouton « Tuer » sur chaque ligne | Sonnet medium | M | U4, G3 | Fusionné | lot1c-S1-simple-rows-int | 91fcc55..ab33a3c | 2026-12-13 18:51 | Demande de Jeremy ; `core/actions.rs` (portée groupe + descendants), `simple/{app_list,mod}.rs`, `confirm.rs` ; confirmation, processus protégés (nom saisi) et identité conservés |

### Vague C5

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| N6 | Affichage regroupé (Problèmes, fil d'alertes) et diagnostic des notifications | Sonnet medium | M | N2, N4, U2, U4, W2, S1 | Fusionné | lot1c-N6-grouped-display | f719cff..be5151f | 2026-12-13 19:15 | `store.rs` (requête groupée), `problems_view.rs`, `diagnostic_view.rs`, `simple/alerts_feed.rs` ; infos masquées par défaut |

### Vague C6

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| N7 | Mesure réelle et revue du lot 1c (R15–R17) | Opus medium | M | N1–N6, S1, Z1 | Fusionné | lot1c-N7-review | fusion 96526d0 | 2026-12-14 07:45 | B1–B4 tenus ; 821/h → 7–23/h (≈19 000/j → 168–360/j) ; 1 important N7-02 (fausse usurpation pipewire-pulse, bloque une publication, antérieur au lot 1c), 6 mineurs ; dérive mémoire collecteur ≈0,9 Mo/h rattachée au point ouvert 11 |

## Lot 2

Plan : [lot 2](plans/2026-12-18-lot2.md). Les 15 évolutions de la section « À planifier », réparties en 14 tâches. E1 à E11 avancent en parallèle, chacune dans son worktree. Même procédure que les lots précédents ; contrôle des nombres avec `grep -c '^| E[0-9]* | .* | <Statut> |' BOARD.md` (les 7 statuts, total 14). Jeremy a demandé de pousser une fois le lot terminé : `lot1` et `master` avancent ensemble, comme depuis le 2026-12-14.

### Synthèse du lot 2

| Statut | Nombre |
|---|---|
| Backlog | 0 |
| Prêt | 0 |
| En cours (agent) | 0 |
| En revue (agent neuf) | 0 |
| Fusionné | 14 |
| Bloqué | 0 |
| Abandonné | 0 |

**Fusionné : 14 / 14**

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| E0 | Contrat partagé : mesures facultatives d'un relevé (GPU, connexions, accès), protocole 3 | Contrôleur | S | — | Fusionné | lot2-E0-contract | — | 2026-12-18 17:45 | — |
| E1 | « Ignorer à l'avenir » : l'alerte ne réapparaît plus, groupes compris | Sonnet | S | E0 | Fusionné | lot2-E1-ignore | c86fdfd..050fad6 | 2026-12-18 23:04 | 3 relectures. Deux détails mineurs à venir sur la même branche |
| E2 | Arrêts du collecteur : trace et relance depuis l'interface | Opus | M | E0 | Fusionné | lot2-E2-collector-stop | 4bcd3a9..3a20544 | 2026-12-19 03:36 | Relecture 2 : approuvée. Mineurs restants : phrase de la bannière sans conseil d'action, drapeau jamais effacé après un refus de version |
| E3 | Analyse IA : un clic, fiche courte, conversation, rendu | Opus | L | E0 | Fusionné | lot2-E3-ai-chat | ..bda5025 | 2026-12-19 03:36 | Relecture 2 : approuvée. Retouches de texte faites. Attente max 10 min avec l'API Claude, dite à l'écran |
| E4 | Réglages : application immédiate, présentation, simple et avancé | Opus | L | E0 | Fusionné | lot2-E4-settings | ..53e8d1a | 2026-12-19 | Relecture 3 : approuvée. Mineur : un plantage de l'appel au collecteur le rend sourd pour la session |
| E5 | Vue avancée : clics, valeurs des groupes, affichage du GPU | Sonnet | M | E0 | Fusionné | lot2-E5-advanced-table | ..61150fe | 2026-12-19 03:36 | Relecture 2 : approuvée. Lit l'usage GPU par GpuUsage::of |
| E6 | Mesure du GPU | Opus | M | E0 | Fusionné | lot2-E6-gpu | ..e32ad58 | 2026-12-19 03:36 | Relecture 2 : approuvée. partial + GpuUsage::of ajoutés |
| E7 | Mesure des accès et des connexions (M9, D3) | Opus | M | E0 | Fusionné | lot2-E7-access | ..a7c07e2 | 2026-12-19 03:36 | Relecture 2 : approuvée. Reste : un programme qui se renomme avant l'usage peut masquer son accès (risque accepté) |
| E8 | Liste du mode simple : en-têtes, tri, « Tuer », aperçu, menu, clics, icônes | Sonnet | L | E0 | Fusionné | lot2-E8-simple-list | ..de2ef71 | 2026-12-19 | Relecture 2 : approuvée (1 critique corrigée : Entrée maintenue). Fusionnée avec la fiche détail (E9) |
| E9 | Fiche détail du mode simple | Sonnet | M | E0 | Fusionné | lot2-E9-detail-sheet | ..446f8ae | 2026-12-19 03:36 | Relecture 2 : approuvée. Mineur : pas de délai avant de relancer la lecture des sources |
| E10 | Période affichée, commune aux deux modes | Opus | M | E0 | Fusionné | lot2-E10-period | ..10a4a08 | 2026-12-19 | Relecture 2 : approuvée (heure d'été, chevauchement, lectures pendant le glissement corrigés) |
| E11 | Installation et désinstallation propres | Opus | M | E0 | Fusionné | lot2-E11-uninstall | 84c7ed5..e93349a | 2026-12-18 23:04 | 2 relectures. Deux détails mineurs à venir sur la même branche |
| E12 | Documentation transverse, revue d'ensemble, build et installation | Sonnet | M | E1 à E11, E13 | Fusionné | lot2-E12-docs | ..2c54dfd | 2026-12-19 | Documentation et aide intégrée (FR/EN) ; revue d'ensemble en 3 parties, puis 3 tours de correctifs (fichier de réglages illisible, GPU partiel, Fermer sur KernelPulse, textes) |
| E13 | Ouvrir l'écran Diagnostic depuis l'interface (écrit en T15, jamais relié à un onglet) | Opus | M | E6 | Fusionné | lot2-E13-diagnostic-tab | ..57415ee | 2026-12-19 | Relecture 2 : approuvée. Barre du haut sur deux lignes |

## Lot 3

Plan : [lot 3](plans/2026-12-19-lot3.md). Analyse locale (statistiques sur l'historique), nouvelles analyses IA, tâches lourdes suspendables et différables. P0 d'abord (contrat, schéma v4, sujets d'analyse), puis P1 à P8 en parallèle, un worktree chacune, puis P9. Modèle : Sonnet partout, effort proportionné à la tâche (aucun Opus). Pousser, construire et installer : seulement sur demande.

### Synthèse du lot 3

| Statut | Nombre |
|---|---|
| Backlog | 0 |
| Prêt | 0 |
| En cours (agent) | 0 |
| En revue (agent neuf) | 0 |
| Fusionné | 17 |
| Bloqué | 0 |
| Abandonné | 0 |

**Fusionné : 17 / 17** (P0 à P12 et correctifs Q1 à Q4)

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| P0 | Contrat partagé : habituel, incidents, tâches, sujets d'analyse, schéma v4 (parent), protocole 4 | Sonnet high | M | — | Fusionné | lot3-P0-contract | 672ff38..a6f37fc | 2026-12-19 | Relecture high : approuvée (3 mineurs : 2 corrigés, 1 note de plan). Fusion 8882116 |
| P1 | Habituel de chaque programme, dérive, tri des fausses alertes (calcul local) | Sonnet high | L | P0 | Fusionné | lot3-P1-baseline | 70c18c1..a1ccc94 | 2026-12-19 | Relecture 1 : approuvée (3 mineurs) |
| P2 | Regroupement des alertes en incidents (calcul local) | Sonnet medium | M | P0 | Fusionné | lot3-P2-incidents | 70c18c1..a1ccc94 | 2026-12-19 | Relecture 3 : approuvée |
| P3 | Dossier IA complet par programme, dates locales | Sonnet medium | M | P0 | Fusionné | lot3-P3-program-dossier | 70c18c1..a1ccc94 | 2026-12-19 | Relecture 2 : approuvée (2 mineurs) |
| P4 | « Expliquer cette alerte », même si le processus a disparu | Sonnet high | M | P0 | Fusionné | lot3-P4-explain-alert | 70c18c1..a1ccc94 | 2026-12-19 | Relecture high 2 : approuvée (2 mineurs : masquage des chemins) |
| P5 | « Faire le point » sur la machine pour une période | Sonnet high | L | P0 | Fusionné | lot3-P5-machine-report | 70c18c1..a1ccc94 | 2026-12-19 | Relecture 1 : approuvée (2 mineurs) |
| P6 | Tâches suspendables : machine à états, énergie, collecteur | Sonnet high | L | P0 | Fusionné | lot3-P6-jobs-core | 70c18c1..a1ccc94 | 2026-12-19 | Relecture high 1 : approuvée (3 mineurs) |
| P7 | Tâches : écrans, analyses IA différées | Sonnet medium | M | P0 | Fusionné | lot3-P7-jobs-ui | 70c18c1..a1ccc94 | 2026-12-19 | Relecture 1 : approuvée (3 mineurs, dont envoi différé à corriger) |
| P8 | Modèle et effort par type d'analyse | Sonnet medium | M | P0 | Fusionné | lot3-P8-model-effort | 70c18c1..a1ccc94 | 2026-12-19 | Relecture 1 : approuvée (1 mineur) |
| P9 | Documentation transverse, revue d'ensemble | Sonnet low | M | P1 à P8 | Fusionné | — | — | 2026-12-20 | — |
| P10 | Intégration : habituel, incidents et énergie reliés aux dossiers IA, à l'hôte de tâches et aux analyses différées | Sonnet high | M | P1 à P8 | Fusionné | lot3-P10-integration | a1ccc94.. | 2026-12-20 | Relecture high |
| P11 | Correctifs mineurs des relectures de P1 à P8 | Sonnet medium | M | P1 à P8 | Fusionné | lot3-P11-minor-fixes | a1ccc94.. | 2026-12-20 | — |
| P12 | Réglages : interrupteurs de l'analyse locale (habituel, tri) dans les Réglages | Sonnet medium | S | P1 | Fusionné | lot3-P12-settings | — | 2026-12-20 | Fusion aa36d1b |
| Q1 | Dossiers : masquage des données personnelles, vérité des mesures absentes, modèle par fournisseur | Sonnet high | L | revue d'ensemble | Fusionné | lot3-Q1-dossier-privacy | aa36d1b.. | 2026-12-20 | Relecture high : approuvée (5 mineurs repris par Q4) |
| Q2 | Analyses différées : consentement, fichier abîmé, deux interfaces, coût par image | Sonnet high | L | revue d'ensemble | Fusionné | lot3-Q2-schedule-safety | aa36d1b.. | 2026-12-20 | Relecture high : approuvée (3 mineurs repris par Q4) |
| Q3 | Mémoire du calcul local, alertes abaissées visibles, noms accessibles, documentation exacte | Sonnet high | L | revue d'ensemble | Fusionné | lot3-Q3-insights-ui | aa36d1b.. | 2026-12-20 | Relecture medium : approuvée |
| Q4 | Finitions : dossier machine masqué, comptes d'autres utilisateurs, doublons, légendes, messages catalogués ; vérification complète | Sonnet high | M | Q1 à Q3 | Fusionné | lot3-Q4-final-fixes | 5457656..7e15620 | 2026-12-20 | Vérification complète : seuls échecs connus + 2 tests sensibles à la charge (relancés seuls : passent) |

## Lot 3b

Plan : [lot 3b](plans/2026-12-22-lot3b.md). L'IA peut demander à consulter l'historique (mesures, démarrages et arrêts, alertes, exécutables) pour expliquer d'où vient un problème : demande du 2026-12-22. Protocole en texte commun aux trois fournisseurs, lectures fermées, bornées, masquées, **autorisées par un clic**. R0 d'abord, puis R1 à R5 et R7 en parallèle, puis R6, puis R9 et R8. Modèle : le plus petit qui suffit (Haiku pour ce qui est cadré par des tests, Sonnet pour vie privée, consentement et interface ; un agent Haiku dont la relecture échoue deux fois repasse sur Sonnet). Pousser, construire et installer : seulement sur demande.

### Synthèse du lot 3b

| Statut | Nombre |
|---|---|
| Backlog | 9 |
| Prêt | 0 |
| En cours (agent) | 0 |
| En revue (agent neuf) | 0 |
| Fusionné | 1 |
| Bloqué | 0 |
| Abandonné | 0 |

**Fusionné : 1 / 10** (R0 à R9)

| ID | Tâche | Agent | Taille | Dépend de | Statut | Branche | Commits | Mis à jour | Note |
|---|---|---|---|---|---|---|---|---|---|
| R0 | Contrat : demande d'historique, lectures, réglage, catalogues | Haiku medium | S | — | Fusionné | lot3b-R0-contract | 3591f12..d8b00e2 | 2026-12-24 | Agent interrompu, travail repris et relu sans agent neuf ; aucun échec de test de plus que sans la tâche |
| R1 | Lecture et validation de la demande du modèle (bloc `kp-history`) | Haiku high | M | R0 | Backlog | — | — | 2026-12-22 | — |
| R2 | Lectures de séries : courbe, système, instances, consommateurs, maxima, habituel | Haiku high | M | R0 | Backlog | — | — | 2026-12-22 | — |
| R3 | Lectures d'événements : démarrages et arrêts, alertes, exécutables, chronologie | Sonnet medium | M | R0 | Backlog | — | — | 2026-12-22 | — |
| R4 | Boucle d'enquête : tours, bornes, refus, abandon | Sonnet medium | L | R0 | Backlog | — | — | 2026-12-22 | — |
| R5 | Consigne du modèle et plage d'historique dans les dossiers | Haiku medium | S | R0 | Backlog | — | — | 2026-12-22 | — |
| R7 | Réglage « laisser l'IA consulter l'historique » | Haiku medium | S | R0 | Backlog | — | — | 2026-12-22 | — |
| R6 | Page IA : carte d'autorisation, journal de l'enquête, branchement | Sonnet medium | M | R1 à R5, R7 | Backlog | — | — | 2026-12-22 | — |
| R9 | De bout en bout (scénario RAM), mesures, vérification complète | Sonnet medium | M | R6 | Backlog | — | — | 2026-12-22 | — |
| R8 | Documentation transverse et aide intégrée | Haiku low | S | R6 | Backlog | — | — | 2026-12-22 | — |

## À planifier

**Les 15 demandes ci-dessous sont réalisées par le lot 2** (section précédente) et restent ici comme spécification.

Demandes de Jeremy pas encore découpées en tâches : aucun ID, aucun statut, hors des compteurs. Chacune deviendra une ou plusieurs tâches d'un prochain lot, avec son plan.

- **2026-12-14 — Analyse IA : revoir l'affichage et simplifier le retour** (`gui/ui/ai_view.rs`, `ai/prompt.rs`). Constaté sur Windows avec Claude API (cible `msedge.exe`) :
  - le rapport est trop long pour la question posée (« qu'est-ce qui utilise ce process ? ») : viser une réponse courte en tête, le détail repliable ;
  - les titres de section restent en anglais dans un rapport en français (« 3. Risks », « 4. Recommended actions ») : ils viennent du prompt ;
  - rendu Markdown : espaces parasites autour du gras (« Disque   : »), puces de niveaux différents mal alignées, commandes PowerShell affichées en texte courant au lieu de blocs de code copiables.
  - **Complété le 2026-12-17 : analyse par défaut en un clic, puis conversation** (recoupe **G8** conversation de suivi et **G13** estimation des jetons du catalogue ; **G3** reste respecté : dossier visible avant l'envoi, envoi seulement sur clic). Constaté sur Windows (cible `claude.exe`) : il faut deux clics (« Préparer », puis « Envoyer ») ; modifier la question efface le dossier préparé (`ai_view.rs`, la question est intégrée au dossier) ; l'en-tête répète deux fois « Rien n'est envoyé sans votre clic » (`ai.intro` et l'aide de la partie) ; le dossier s'affiche brut, avec les balises `<<<UNTRUSTED_DATA…>>>` ; chaque envoi est indépendant : le contrat `AiProvider::analyze(system, context)` n'envoie qu'un message (Claude API, Gemini) et Claude en ligne de commande tourne avec `--no-session-persistence`. Attendu :
    - **analyse par défaut** : à l'ouverture de la page sur un processus, le dossier est préparé localement (rien n'est envoyé) ; un seul bouton principal « Analyser <programme> » ; dessous, une ligne repliée « Voir ce qui sera envoyé (≈ N jetons) », où le dossier est présenté lisiblement (les balises de sécurité restent dans ce qui est envoyé) ;
    - **nouveau prompt par défaut** (`ai/prompt.rs`) : une fiche courte (environ 250 mots), titres dans la langue de l'interface, fournis par le prompt et non traduits par le modèle : **En bref** (une ou deux phrases : ce qu'est le programme, comportement normal ou non) ; **Ce que c'est** (éditeur, rôle, raison des instances multiples) ; **Consommation** (CPU, mémoire, disque comparés à l'habituel pour ce programme) ; **Points d'attention** (seulement s'il y en a, sinon « Rien d'inquiétant ») ; **Que faire** (3 actions au plus, commandes en blocs de code) ; **Pour aller plus loin** (2 ou 3 questions suggérées). Les règles de sécurité actuelles du prompt sont conservées telles quelles ; « En bref » est mis en évidence en tête ;
    - **mode conversation** : sous la fiche, un fil (questions de l'utilisateur, réponses du modèle) et une zone « Poser une autre question sur <programme> » avec « Envoyer » ; les questions suggérées (tirées de la fiche, liste fixe en repli : « Pourquoi autant de mémoire ? », « Puis-je le fermer sans risque ? », « Comment l'empêcher de démarrer ? ») remplissent seulement la zone de saisie, sans rien envoyer ni déclencher d'action ; les réponses de suivi sont courtes et répondent directement à la question ;
    - **consentement** : chaque question part sur un clic ; le dossier reste figé pendant toute la conversation (celui qu'on a vu) ; « Nouvelle analyse » rafraîchit le dossier et vide le fil ; l'avertissement fixe (« Une IA peut se tromper… ») reste sous chaque réponse ;
    - **fournisseurs** : le contrat devient « dossier + tours de conversation » ; Claude API envoie la suite des messages, avec le dossier mis en cache (prompt caching) pour réduire le coût des questions suivantes ; Gemini, les tours `user` / `model` ; Claude en ligne de commande reste sans historique de session : KernelPulse renvoie à chaque fois le dossier et l'échange complet ;
    - **coût** : tout est renvoyé à chaque question, donc le coût augmente ; jetons affichés par réponse ; conversation plafonnée (par exemple 10 échanges), le plafond expliqué à l'utilisateur ;
    - la conversation n'est pas enregistrée et se perd au changement de processus (sauvegarde : **G10**, plus tard) ; l'en-tête ne garde qu'une seule fois la phrase sur la confidentialité ;
    - tests : rien n'est envoyé à l'ouverture de la page ; le dossier envoyé est identique à celui affiché ; une question suggérée ne déclenche aucun envoi ; chaque fournisseur reçoit tous les tours dans l'ordre ; le plafond d'échanges est respecté ; titres de la fiche en français et en anglais.
- **2026-12-14 — Mode simple : aperçu des consommations sur chaque ligne de la liste des programmes**, inspiré d'AppControl : mini-courbe de l'historique récent et valeur actuelle mise en évidence (pastille colorée quand elle est élevée), triables par ressource (CPU, mémoire, disque, réseau). Voir [APPCONTROL.md](../APPCONTROL.md).
- **2026-12-14 — Mode simple : menu par ligne**, inspiré d'AppControl : un bouton sur chaque ligne ouvre un menu d'actions (Tuer, Priorité, Événements…, Détails…), les actions indisponibles grisées. À articuler avec le bouton « Tuer » ajouté par S1.
- **2026-12-14 — Mode simple : revoir la fiche détail**, inspirée d'AppControl : boutons d'action en tête, tuiles de consommation (CPU, mémoire, disque, téléchargement, envoi), bloc « À propos » (description en langage clair), bloc « Fichier » (nom, version, dates de création et de modification, première apparition, éditeur, pays, lien vers les propriétés système).
- **2026-12-14 — Clics sur une ligne : qu'ils se déclenchent aussi sur le nom du processus** (sélection au clic gauche, menu au clic droit). Constaté par Jeremy, cause à confirmer à la planification :
  - vue avancée (`gui/ui/process_table.rs`) : le clic est lu sur la réponse de la ligne, mais le nom (et les autres cellules) est dessiné avec `ui.label` ; un label egui sélectionnable par défaut peut capter le clic à la place de la ligne ;
  - mode simple (`gui/ui/simple/app_list.rs`) : à l'inverse, la ligne n'écoute que le survol et seul le bouton du nom sélectionne ; un clic ailleurs sur la ligne (éditeur, badges, description) ne fait rien.
  - Attendu : toute la ligne réagit au clic, nom compris, dans les deux modes ; test d'interface (egui_kittest) qui clique sur le nom.
- **2026-12-14 — Vue avancée : prendre en compte le CPU et le GPU**, dans l'esprit des onglets CPU / Mémoire / Disque / GPU / Réseau d'AppControl. État actuel : le CPU a déjà ses jauges par cœur, sa courbe et sa colonne ; le GPU n'existe que dans l'onglet Diagnostic (inventaire et capacité « Utilisation du GPU »), sans jauge, courbe ni colonne. À préciser avec Jeremy ce qui manque côté CPU. Côté GPU : jauge et courbe globales, colonne GPU par processus, à étudier selon ce que chaque OS fournit (Windows : compteurs « GPU Engine » ; Linux : `fdinfo` DRM selon le pilote ; `sysinfo` ne donne que l'inventaire) ; budgets de ressources à respecter.
- **2026-12-14 — Désinstallation propre (Windows et Linux), avec le futur installateur (I6 : MSI / winget, `.deb`, AppImage / Flatpak)**. Constat sur Windows : sans installateur, supprimer le dossier des programmes laisse l'entrée `kernelpulse-collector` de la clé `Run` (lancement d'un fichier absent à chaque session, entrée visible dans les applications de démarrage), les données de `%APPDATA%\kernelpulse\` et la clé d'API du gestionnaire d'identification ; l'ordre manuel actuel est `--uninstall-autostart` d'abord, puis arrêt des deux programmes, puis suppression. Attendu :
  - la désinstallation arrête le collecteur et l'interface, retire le démarrage automatique (clé `Run` sous Windows, entrée `~/.config/autostart` sous Linux) et l'empreinte enregistrée ;
  - elle propose, sans l'imposer, de supprimer aussi l'historique, les réglages et les clés d'API du trousseau ; par défaut les données sont conservées ;
  - KernelPulse apparaît dans « Applications installées » (Windows) ;
  - procédure manuelle documentée dans `docs/BUILD.md` et `docs/BUILD.fr.md` en attendant l'installateur.
- **2026-12-14 — Mode simple : en-têtes de colonne et tri par colonne dans la liste « Applications »** (`gui/ui/simple/app_list.rs`, `simple/mod.rs`). Constat : la liste n'a pas d'en-têtes (Application et éditeur, Processus, Signature, Impact, Description, action « Tuer ») et son ordre est fixe (impact, puis CPU, puis mémoire, puis nom ; `app_list.rs`, `rows.sort_by`). Attendu :
  - une ligne d'en-têtes alignée sur les colonnes, qui reste visible au défilement ;
  - clic sur un en-tête = tri par cette colonne, second clic = ordre inverse, indicateur de sens (flèche) ; colonnes triables : nom, nombre de processus, signature, impact ; la description et « Tuer » ne trient pas ;
  - tri stable (départage par nom) et mémorisé entre deux lancements ; l'ordre actuel reste le défaut ;
  - accessibilité : en-têtes au clavier, sens du tri annoncé au lecteur d'écran ; reprendre si possible le modèle de tri de la vue avancée (`SortKey`, `process_table.rs`) ;
  - à articuler avec l'aperçu des consommations par ligne (même section) : ses colonnes CPU, mémoire, disque et réseau seront triables aussi.
- **2026-12-14 — Mode simple : le bouton « Tuer » chevauche les colonnes quand la fenêtre est étroite** (`gui/ui/simple/app_list.rs`). Constaté sur Windows (capture : « Tuer » posé sur le badge d'impact). Cause trouvée à la lecture du code, à confirmer par un test : `column()` place chaque cellule à `next_widget_position().x` avec une largeur fixe (icône 28 + 200 + 170 + 130 + 100 px) sans tenir compte de la zone allouée au contenu, donc les cellules débordent sous le bouton, qui est réservé à droite (`KILL_WIDTH` 96 px). Avec la fenêtre minimale (900 px) moins le panneau latéral (360 px par défaut, redimensionnable), il reste environ 540 px, pour un besoin d'environ 760 px. Attendu :
  - le bouton « Tuer » n'est jamais recouvert ni ne recouvre une cellule, à toute largeur ;
  - colonnes adaptatives : la description disparaît d'abord, puis les badges passent en icône seule (texte en infobulle et pour le lecteur d'écran), puis le nom et l'éditeur se tronquent avec « … » ; sinon défilement horizontal ;
  - test d'interface (egui_kittest) à 900 px avec le panneau latéral ouvert : rectangles des cellules et du bouton disjoints ;
  - à faire en même temps que les en-têtes de colonne (même section), qui devront suivre les mêmes largeurs.
- **2026-12-14 — Choix de la période affichée, en mode simple comme en mode avancé**, à la manière d'AppControl (liste 5 min / 3 h / 1 jour / 3 jours / 14 jours / 30 jours et bandeau d'aperçu pour déplacer la fenêtre). État actuel : mode simple, ligne de temps fixe sur la dernière heure (`simple/mod.rs`, `TIMELINE_SECS` = 3 600, 240 points), avec zoom à la souris seulement ; vue avancée, courbes limitées à l'historique en mémoire (`memory_window_secs`, 10 min par défaut), sans choix ; seul l'onglet Historique propose une période (1 h, 6 h, 1 jour, 1 semaine). Attendu :
  - un sélecteur de période commun aux deux modes (même composant, choix mémorisé), avec un bandeau d'aperçu pour déplacer et redimensionner la fenêtre affichée ;
  - la vue avancée lit l'historique enregistré au-delà de la fenêtre en mémoire ; les périodes longues s'appuient sur les agrégats par minute et par heure ;
  - une période plus longue que la rétention configurée est grisée, avec la raison (lien vers les réglages de rétention) ; pas de palier payant ;
  - coût à mesurer : requêtes bornées en nombre de points, budgets CPU et mémoire de l'interface respectés.
- **2026-12-14 — Mode simple : icônes d'accès sur chaque ligne de la liste « Applications »** (caméra, micro, position, réseau), à la manière d'AppControl : icône mise en évidence (pastille colorée) quand l'accès est en cours, discrète quand il a servi récemment, absente sinon ; infobulle avec l'heure du dernier usage ; le texte de l'infobulle est aussi lu par le lecteur d'écran (la couleur n'est jamais le seul signal). État actuel : rien de cela n'existe ; le réseau n'est mesuré que par interface (`model.rs`, `SystemInfo.net`), pas par processus. Recoupe deux entrées du catalogue de fonctionnalités, à réaliser d'abord : **M9** (accès caméra, micro, position) et **D3** (connexions réseau par application) ; sources prévues dans `docs/APPCONTROL.md` :
  - Windows : registre `CapabilityAccessManager\ConsentStore` (webcam, microphone, location ; dates de début et de fin d'usage par application, sans droits administrateur) ; réseau via `GetExtendedTcpTable` / `GetExtendedUdpTable` ;
  - Linux : micro via PipeWire / PulseAudio, caméra via les `/dev/video*` ouverts, position via GeoClue, réseau via `/proc/net/*` et `sock_diag` ;
  - une source absente sur un système (pas de GeoClue, pilote sans information) est dite dans l'onglet Diagnostic, jamais affichée comme « aucun accès » ;
  - coût à mesurer : balayage léger (cadence du collecteur), budgets CPU du collecteur et de l'interface respectés ;
  - aucun verdict : l'icône dit qu'un accès a lieu, pas s'il est légitime ; la fiche détail reprend le même historique d'accès ;
  - à articuler avec les en-têtes, le tri et les colonnes adaptatives de la liste (même section).
- **2026-12-15 — Vue avancée, mode groupé : montrer les valeurs des instances dans les premières colonnes** (`gui/ui/process_table.rs`, `group_programs`, `group_row`). Constaté sur Windows (capture : lignes `msedgewebview2.exe (14)`, `claude.exe (12)`, `chrome.exe (58)`) : sur la ligne d'un programme, les colonnes PID, Utilisateur, NI et S restent vides ; `group_row` ne remplit que CPU, mémoire, threads, lecture, écriture et durée. Attendu :
  - chaque cellule PID, Utilisateur, NI et S de la ligne groupée concatène les valeurs de ses instances, séparées par des virgules et sans doublon : un utilisateur commun aux 58 instances ne s'affiche qu'une fois. Les PID sont triés par ordre croissant ; les autres valeurs suivent l'ordre du premier PID qui les porte. Une valeur inconnue (utilisateur ou priorité non lus) est ignorée, et la cellule reste vide si aucune n'est connue ;
  - 5 valeurs au plus. Au-delà, la cellule montre les 5 premières suivies de « … » (ex. `1204, 1288, 1302, 1410, 1502, …`). La cellule est aussi coupée par « … » quand sa largeur ne suffit pas ;
  - après un survol d'au moins 1 s sur une cellule coupée (par le nombre de valeurs ou par la largeur), une infobulle affiche toutes ses valeurs, à la ligne, avec leur nombre en tête (« 58 PID »). Ce délai d'1 s ne s'applique qu'à ces cellules : le délai global d'egui (`style.interaction.tooltip_delay`) reste celui des autres infobulles. Il faut donc chronométrer le survol de chaque cellule, ou vérifier à la planification si egui 0.38 permet un délai par réponse. Le même contenu s'affiche au focus clavier et sert de libellé au lecteur d'écran, comme pour `help_icon` ;
  - la colonne Commande reste vide : concaténées, des lignes de commande longues seraient illisibles. À confirmer avec Jeremy ;
  - le calcul (valeurs distinctes, limite, texte affiché, texte complet) se fait dans une fonction pure, testée sans interface. Il est fait une fois à la construction du groupe (`group_programs`), pas à chaque image, pour respecter le budget CPU de l'interface ;
  - le tri ne change pas (`compare_groups`) : PID trie par le plus petit PID, et Utilisateur, NI et S trient par nom de programme ;
  - les textes (séparateur, en-tête de l'infobulle) sont traduits en français et en anglais dans les catalogues.
- **2026-12-17 — Réglages : appliquer chaque réglage au clic, revoir la présentation, un mode simple et un mode avancé par partie** (`gui/ui/settings_view.rs`, `retention_view.rs`, `ui/mod.rs` `sync_theme`). Constaté sur Windows : choisir « Sombre » ne change pas le thème. Cause trouvée à la lecture du code : la page modifie un brouillon (`App::settings_draft`), appliqué seulement par le bouton « Appliquer et enregistrer », placé tout en bas sous l'Analyse IA et donc invisible ; `sync_theme` ne lit que les réglages appliqués. Seules la langue et la mise en pause des notifications s'appliquent tout de suite ; tout le reste attend ce bouton (thème, taille du texte, collecte, conservation, écriture sur disque, seuils, notifications, IA). Proposition validée par Jeremy pour la todo :
  - **application immédiate** : chaque contrôle applique et enregistre le réglage (fichier de réglages et rechargement par le collecteur, `reload_settings`) dès qu'il change ; les curseurs au relâchement (pas pendant le glissement : le texte changerait de taille sous la souris et le fichier serait réécrit à chaque image) ; les champs de saisie à la validation ou à la perte du focus. Le bouton « Appliquer et enregistrer » disparaît ; un retour discret confirme l'enregistrement, et une erreur d'écriture est signalée. La clé d'API garde son bouton « Enregistrer » (secret) ;
  - **confirmation pour ce qui supprime des données** : raccourcir une durée de conservation ou baisser le plafond de taille ouvre une fenêtre qui dit ce qui sera supprimé au prochain nettoyage, avec Annuler ; « Purger maintenant » garde sa confirmation ;
  - **« Valeurs par défaut »** devient un « Rétablir les valeurs par défaut » par partie ;
  - **présentation** : liste des parties à gauche, une carte par partie à droite (titre, une phrase d'explication, réglages simples) ; en bas de chaque carte, « Réglages avancés ▾ » déplie le détail ; ce volet est ouvert par défaut quand l'application est en mode avancé, et son état ouvert ou fermé est retenu ;
  - **regroupement** (simple → avancé) :
    - Apparence : thème, langue, taille du texte → aucun réglage avancé ;
    - Collecte : préréglage « Réactivité » (Économe / Équilibré / Réactif, qui fixe `refresh_ms`, `persist_every_secs`, `memory_window_secs`) → actualisation, durée des graphes, une mesure toutes les…, processus par mesure ;
    - Historique (Conservation et Écriture sur disque réunies) : préréglage Léger / Standard / Long terme, taille actuelle et estimée, Purger maintenant → tableau des durées, événements, anomalies, plafond de taille, délai d'écriture sur disque ;
    - Alertes (les seuils) : préréglage « Sensibilité » (Faible / Normale / Élevée) → les 12 seuils rangés en CPU, mémoire, disque, processus ;
    - Notifications : activer, préréglage, pause → types d'alertes ;
    - Analyse IA : fournisseur, clé → modèle, programme en ligne de commande ;
    - « Réactivité » et « Sensibilité » n'existent pas encore : les valeurs de chaque cran sont à définir à la planification (le cran du milieu reprend les valeurs par défaut actuelles) ; quand des valeurs avancées ne correspondent à aucun cran, le préréglage affiche « Personnalisé », comme pour la conservation ;
  - **libellés à clarifier** : « Écriture de l'historique toutes les (s) » (`persist_every_secs`) désigne la fréquence d'une mesure enregistrée, pas l'écriture sur disque (`flush_interval_secs`, « Délai d'écriture ») ; à renommer, par exemple « Une mesure enregistrée toutes les… ». « Rafraîchissement (ms) » passe en secondes ;
  - tests : chaque réglage modifié est appliqué sans action supplémentaire (thème sombre compris), une durée raccourcie demande confirmation et Annuler ne change rien, les préréglages retombent sur « Personnalisé » ; textes en français et en anglais.
- **2026-12-18 — « Ignorer à l'avenir » : la notification ne doit plus réapparaître** (`core/analyzer.rs`, `gui/ui/problems_view.rs` `ignore_program`). Constaté le 2026-12-14 sur Windows avec la version installée avant la fusion de `lot1` : après le clic, l'alerte « nouvelle application » revenait aussitôt. Cause lue dans l'ancien code : les anomalies venues de la surveillance des exécutables étaient remises à chaque cycle sans relire les règles d'ignorance. Le code actuel retire les épisodes couverts par une règle (`episodes.retain`), ce qui corrige probablement le cas ; pas encore revérifié dans l'application. Attendu :
  - tests à écrire d'abord : une règle ajoutée pendant qu'une alerte « nouvelle application » est affichée, pour un programme seul puis pour un groupe du même dossier. Le test actuel (`ignored_program_creates_no_episode`) ne couvre que l'alerte de mémoire ;
  - alertes groupées, à confirmer par ces tests : un épisode de groupe ne retient que le chemin du dernier programme ajouté (`record_group`, `e.exe`). Ignorer ce programme retirerait donc tout le groupe, et ignorer un autre programme du groupe n'aurait aucun effet. Attendu : seul le programme ignoré quitte le groupe, qui disparaît quand il est vide ;
  - vérification sur Windows avec le collecteur lancé : l'alerte disparaît au clic et ne revient ni au cycle suivant, ni après un redémarrage du collecteur ou de l'interface.
- **2026-12-18 — Arrêts du collecteur : en garder la trace et pouvoir le relancer depuis l'interface** (`kernelpulse-collector/src/main.rs`, `run.rs`, `gui/ui/mod.rs` `source_banner`). Constaté le 2026-12-14 sur Windows : collecteur arrêté vers 11:59, historique interrompu jusqu'à 15:12, rien dans `collector.log`. Il avait été lancé depuis un terminal de l'application Claude, qui l'a tué en fermant ce terminal. Le code n'écrit rien lors d'un arrêt normal (`finish` ne journalise que les erreurs) et n'installe aucun `panic hook`. Attendu :
  - **journal** : chaque arrêt demandé écrit sa raison (fin de session, Ctrl+C, demande d'arrêt) ; un `panic hook` écrit l'erreur dans `collector.log` ;
  - **arrêt brutal** : un processus tué ne peut rien écrire. Au démarrage suivant, le collecteur détecte que le précédent ne s'est pas terminé proprement et le note, avec l'heure du dernier enregistrement ;
  - **bandeau « Collecteur absent »** : il indique l'heure du dernier enregistrement et propose un bouton « Démarrer le collecteur », qui le lance détaché de l'interface (il continue quand on la ferme). Un échec de lancement est affiché ;
  - le conseil `--install-autostart` n'apparaît que si le démarrage automatique n'est pas installé ; aujourd'hui le texte est le même dans tous les cas ;
  - textes en français et en anglais.

- **2026-12-19 — Analyse locale avant le LLM : habituel de chaque programme, tri des fausses alertes, incidents, dérive** (`core/insights/`, `analyzer.rs`, `problems_view.rs`, `simple/app_card.rs`) → lot 3, P1 et P2. Constaté sur l'historique réel (lecture seule) : 61 % des alertes sont des redémarrages en boucle, 50 alertes de fuite mémoire sur 57 jugeables restent dans la plage habituelle du programme, 1 877 alertes forment 198 incidents. Calcul **statistique, sans dépendance, tout en local** ; le tri abaisse la gravité (jamais Critique, Usurpation ni Nouvelle application), dit pourquoi, se coupe par un réglage.
- **2026-12-19 — Trois analyses IA de plus** (`kernelpulse-ai/context_*.rs`, `ai_view.rs`) → lot 3, P3, P4 et P5 : dossier complet par programme (toutes les instances, éditeur, GPU, habituel, tendance ; dates locales, la date UTC non dite est corrigée) ; « Expliquer cette alerte » à partir de l'historique, même si le processus a disparu (demande d'enregistrer le programme parent de chaque démarrage : schéma v4) ; « Faire le point » sur la machine pour une période.
- **2026-12-19 — Tâches lourdes suspendables, reprenables et différables** (`core/jobs/`, `platform/power.rs`, collecteur, onglet Diagnostic) → lot 3, P6 et P7 : déclencheurs maintenant / quand le PC est inactif / à telle heure, conditions sur secteur et inactif, point de reprise, état visible. Une analyse IA différée garde le dossier figé que l'utilisateur a validé et ne part que si l'interface est ouverte.
- **2026-12-19 — Modèle et effort proportionnés par type d'analyse** (`kernelpulse-ai/factory.rs`, `settings_view.rs`) → lot 3, P8 : fiche medium, alerte low, point high, plafonnés par le réglage ; modèle par type en option ; dit à l'écran avant l'envoi.

## Procédure de mise à jour

Seul le contrôleur édite ce fichier, dans son extrait de `lot1`, jamais dans un worktree de tâche (les agents de tâche et de relecture n'y touchent pas : sinon conflits de fusion) et jamais sur `master`. Avant de créer `lot1`, commiter ce fichier sur `master` (`chore(board): initial board`), puis créer `lot1` à partir de là.

À chaque transition d'une tâche :

1. Éditer la ligne de la tâche : Statut, Branche (`lot1-Txx-…`), Commits (`base7..head7` de la branche de tâche ; le hash de fusion va dans le Journal), Mis à jour (`AAAA-MM-JJ HH:MM Europe/Paris`). T26 (manuelle) est déplacée par le contrôleur après validation de Jeremy dans le chat.
2. Recompter la synthèse (nombres par statut et « Fusionné : n / 38 ») et la date de dernière mise à jour ; contrôler chaque nombre avec `grep -c '^| T.* | <Statut> |' BOARD.md` (les 7 statuts, total 38).
3. Ajouter une ligne au Journal : `- AAAA-MM-JJ HH:MM — Txx : ancien → nouveau statut (raison ou hash de fusion)`.
4. Quand une tâche devient Fusionné : passer de Backlog à Prêt chaque tâche qui remplit la règle de la section Statuts (dépendances Fusionnées et vagues précédentes terminées).
5. Commiter chaque transition sur `lot1` (`chore(board): Txx <nouveau statut>`) ; ne pousser `lot1` qu'avec la fusion (commit `chore(board): Txx fusionnée` juste après la fusion `--no-ff`). Jamais `master`.
6. Bloqué exige une raison dans Note ; il se lève (retour à Prêt ou En cours) une fois la cause résolue, avec une ligne de Journal. Tout passage à Abandonné ou Bloqué est inscrit au Journal. Ne jamais supprimer de ligne (utiliser Abandonné).

Lot 1b : même procédure. La synthèse du lot 1b se recompte à part (« Fusionné : n / 16 ») ; contrôle des nombres avec `grep -c '^| [WUGZ][0-9].* | <Statut> |' BOARD.md` (les 7 statuts, total 16). Les lignes du lot 1b ne commencent jamais par « | T » : les contrôles du lot 1 (total 38) restent inchangés.

Lot 3 : même procédure ; la synthèse du lot 3 se recompte à part (« Fusionné : n / 12 ») ; contrôle des nombres avec `grep -c '^| P[0-9] | .* | <Statut> |' BOARD.md`.

Lot 1c : même procédure ; la synthèse du lot 1c se recompte à part (« Fusionné : n / 8 ») ; contrôle des nombres avec `grep -c '^| [NS][0-9] | .* | <Statut> |' BOARD.md` (les 7 statuts, total 8).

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
- 2026-12-13 11:55 — lot 1b : 15 tâches ajoutées (W1–W6, U1–U5, G1–G3, Z1 ; vagues B1–B6), plan `plans/2026-12-13-lot1b.md` ; synthèse propre « Fusionné : 0 / 15 » ; compteurs du lot 1 inchangés (36 / 38) ; dépendances de T26 et T27 inchangées (points ouverts 1 et 2 en attente de Jeremy)
- 2026-12-13 11:55 — W1 : Backlog → Prêt (aucune dépendance)
- 2026-12-13 11:55 — W2 : reste Backlog (dépend de W1 : type `Batch`, écart par rapport au brief)
- 2026-12-13 11:55 — W3 : Backlog → Prêt (aucune dépendance)
- 2026-12-13 11:55 — U1 : Backlog → Prêt (aucune dépendance)
- 2026-12-13 12:03 — lot 1c : 8 tâches ajoutées (N1–N7, S1 ; vagues C1–C6), plan `plans/2026-12-13-lot1c.md` ; synthèse propre « Fusionné : 0 / 8 » ; N1 : Backlog → Prêt (aucune dépendance) ; compteurs des lots 1 (36 / 38) et 1b (0 / 15) inchangés
- 2026-12-13 12:13 — lot 1c : plan corrigé après relecture indépendante (N3 dépend aussi de W1 ; N7 de Z1 ; banc N1 en deux parties ; alertes de sécurité exemptées de la grâce ; identité par processus conservée pour les genres à PID stable ; relecteurs Opus pour N2 et N4) ; compteurs inchangés
- 2026-12-13 12:16 — W1 : Prêt → En cours (agent)
- 2026-12-13 12:16 — W3 : Prêt → En cours (agent)
- 2026-12-13 12:16 — U1 : Prêt → En cours (agent)
- 2026-12-13 12:16 — N1 : Prêt → En cours (agent)
- 2026-12-13 12:43 — W1 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 12:44 — N1 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 12:56 — N1 : En revue (agent neuf) → Fusionné (fusion 2c312d5)
- 2026-12-13 12:56 — N2 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 12:56 — W3 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 13:00 — W3 : En revue (agent neuf) → Fusionné (fusion cb63993)
- 2026-12-13 13:00 — U1 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 13:01 — N2 : Prêt → En cours (agent)
- 2026-12-13 13:04 — W1 : En revue (agent neuf) → Fusionné (fusion 1a5e33e)
- 2026-12-13 13:04 — W2 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 13:05 — W2 : Prêt → En cours (agent)
- 2026-12-13 13:25 — U1 : En revue (agent neuf) → Fusionné (fusion 6c7abfe)
- 2026-12-13 13:25 — U2 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 13:25 — U3 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 13:25 — G1 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 13:25 — N2 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 13:25 — W2 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 13:25 — U2 : Prêt → En cours (agent)
- 2026-12-13 13:26 — U3 : Prêt → En cours (agent)
- 2026-12-13 13:26 — G1 : Prêt → En cours (agent)
- 2026-12-13 13:46 — W2 : En revue (agent neuf) → Fusionné (fusion c26653b)
- 2026-12-13 13:46 — W4 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 13:54 — N2 : En revue (agent neuf) → Fusionné (fusion b65e3fa)
- 2026-12-13 13:54 — N3 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 13:55 — W4 : Prêt → En cours (agent)
- 2026-12-13 13:55 — N3 : Prêt → En cours (agent)
- 2026-12-13 13:58 — G1 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 13:58 — U3 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 14:03 — U3 : En revue (agent neuf) → Fusionné (fusion a56e6d9)
- 2026-12-13 14:04 — U2 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 14:09 — U2 : En revue (agent neuf) → Fusionné (fusion 8a5f8bd)
- 2026-12-13 14:09 — U4 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 14:10 — U4 : Prêt → En cours (agent)
- 2026-12-13 14:31 — N3 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 14:48 — N3 : En revue (agent neuf) → Fusionné (fusion 8c93671)
- 2026-12-13 14:48 — W4 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 14:48 — U4 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 14:56 — G1 : En revue (agent neuf) → Fusionné (fusion 083a5eb)
- 2026-12-13 14:56 — G2 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 15:00 — U4 : En revue (agent neuf) → Fusionné (fusion a8df396)
- 2026-12-13 15:00 — G2 : Prêt → En cours (agent)
- 2026-12-13 15:27 — G2 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 15:36 — G2 : En revue (agent neuf) → Fusionné (fusion 9a76af2)
- 2026-12-13 15:52 — W4 : En revue (agent neuf) → Fusionné (fusion 6a1dd64)
- 2026-12-13 15:52 — W5 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 15:53 — W5 : Prêt → En cours (agent)
- 2026-12-13 16:24 — W5 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 16:45 — W5 : En revue (agent neuf) → Fusionné (fusion 7bae3df)
- 2026-12-13 16:45 — G3 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 16:45 — W6 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 16:45 — N4 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 16:45 — G3 : Prêt → En cours (agent)
- 2026-12-13 16:45 — W6 : Prêt → En cours (agent)
- 2026-12-13 16:46 — N4 : Prêt → En cours (agent)
- 2026-12-13 17:14 — N4 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 17:16 — G3 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 17:27 — G3 : En revue (agent neuf) → Fusionné (fusion 9ab4010)
- 2026-12-13 17:27 — S1 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 17:28 — S1 : Prêt → En cours (agent)
- 2026-12-13 17:37 — N4 : En revue (agent neuf) → Fusionné (fusion 5a67d60)
- 2026-12-13 17:37 — N5 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 17:37 — N5 : Prêt → En cours (agent)
- 2026-12-13 17:49 — S1 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 18:08 — N5 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 18:47 — N5 : En revue (agent neuf) → Fusionné (fusion 009c425)
- 2026-12-13 18:48 — W6 : En cours (agent) → Bloqué (budget d'écriture non tenu, arrêt selon le plan)
- 2026-12-13 19:40 — décision Jeremy « Applique les 2 » : W7 ajoutée (révision du schéma d'écriture, Prêt) ; W6 : Bloqué → Backlog (relancée après W7, puis révision du budget < 50 Mo/j) ; lot 1b : 16 tâches
- 2026-12-13 18:51 — S1 : En revue (agent neuf) → Fusionné (fusion c9157a1)
- 2026-12-13 18:51 — N6 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 18:51 — N6 : Prêt → En cours (agent)
- 2026-12-13 19:10 — N6 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 19:15 — N6 : En revue (agent neuf) → Fusionné (fusion 404dd37)
- 2026-12-13 21:13 — W7 : Prêt → En cours (agent)
- 2026-12-13 22:01 — W7 : En cours (agent) → En revue (agent neuf)
- 2026-12-13 22:21 — W7 : En revue (agent neuf) → Fusionné
- 2026-12-13 22:21 — W6 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-13 22:22 — W6 : Prêt → En cours (agent)
- 2026-12-14 02:10 — W6 : En cours (agent) → En revue (agent neuf)
- 2026-12-14 02:19 — W6 : En revue (agent neuf) → Fusionné (W6 fusionnée (a5e8994), check complet vert ; budget d'écriture révisé à 520 Mo/jour)
- 2026-12-14 02:19 — U5 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-14 02:19 — U5 : Prêt → En cours (agent)
- 2026-12-14 02:44 — U5 : En cours (agent) → En revue (agent neuf)
- 2026-12-14 02:53 — U5 : En revue (agent neuf) → Fusionné (U5 fusionnée (fa880ae) ; Z1 lancée)
- 2026-12-14 02:53 — Z1 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-14 02:53 — Z1 : Prêt → En cours (agent)
- 2026-12-14 05:00 — Z1 : En cours (agent) → En revue (agent neuf)
- 2026-12-14 05:12 — Z1 : En revue (agent neuf) → Fusionné (Z1 fusionnée (548ce1f), check complet vert ; lot 1b complet ; N7 lancée)
- 2026-12-14 05:12 — N7 : Backlog → Prêt (dépendances fusionnées)
- 2026-12-14 05:12 — N7 : Prêt → En cours (agent)
- 2026-12-14 07:34 — N7 : En cours (agent) → En revue (agent neuf)
- 2026-12-14 07:45 — N7 : En revue (agent neuf) → Fusionné (N7 fusionnée (96526d0), check complet vert ; lots 1b et 1c complets)
- 2026-12-14 10:25 — Section « À planifier » ajoutée : 4 demandes de Jeremy (analyse IA ; aperçu des consommations, menu par ligne et fiche détail du mode simple, inspirés d'AppControl), sans tâche ni statut ; compteurs inchangés
- 2026-12-14 10:40 — « À planifier » : 2 demandes de Jeremy ajoutées (clic sur le nom du processus ; CPU et GPU dans la vue avancée) ; compteurs inchangés
- 2026-12-14 15:20 — « À planifier » : demande de Jeremy ajoutée (désinstallation propre avec le futur installateur) ; compteurs inchangés
- 2026-12-14 15:55 — « À planifier » : demande de Jeremy ajoutée (en-têtes de colonne et tri dans la liste du mode simple) ; compteurs inchangés
- 2026-12-14 16:50 — « À planifier » : 2 demandes de Jeremy ajoutées (bouton « Tuer » qui chevauche quand la fenêtre est étroite ; choix de la période affichée en mode simple et avancé) ; compteurs inchangés
- 2026-12-14 17:05 — « À planifier » : demande de Jeremy ajoutée (icônes d'accès caméra, micro, position, réseau sur chaque ligne du mode simple ; dépend de M9 et D3) ; compteurs inchangés
- 2026-12-15 09:24 — « À planifier » : demande de Jeremy ajoutée (valeurs des instances concaténées dans les premières colonnes du mode groupé de la vue avancée, 5 au plus, infobulle complète après 1 s de survol) ; compteurs inchangés
- 2026-12-17 14:19 — « À planifier » : demande de Jeremy ajoutée (réglages appliqués au clic, thème sombre compris ; nouvelle présentation ; mode simple et avancé par partie) ; compteurs inchangés
- 2026-12-17 14:33 — « À planifier » : entrée « Analyse IA » du 2026-12-14 complétée à la demande de Jeremy (analyse par défaut en un clic avec une fiche courte, puis conversation de suivi ; recoupe G8 et G13) ; compteurs inchangés
- 2026-12-18 17:14 — « À planifier » : 2 demandes ajoutées avec l'accord de Jeremy (« Ignorer à l'avenir » qui réapparaît ; trace des arrêts du collecteur et relance depuis l'interface) ; compteurs inchangés
- 2026-12-18 17:45 — Lot 2 planifié et lancé à la demande de Jeremy : 15 évolutions en 13 tâches ; E0 fusionnée (5784516) ; E1 à E11 : En cours (agent), en parallèle
- 2026-12-18 19:00 — Lot 2 : la suite de référence lancée avant les travaux avait remplacé la vraie entrée de démarrage du collecteur (défaut ancien du test `autostart` sous Windows) ; entrée réparée par `--install-autostart`, test corrigé et fusionné (84c7ed5). Référence avant lot 2 sous Windows ARM64 : 991 tests réussis, 35 en échec. Erreurs clippy propres à Windows corrigées (f84b45f)
- 2026-12-18 19:10 — E13 ajoutée au lot 2 : l'écran Diagnostic livré par T15 n'est ouvert par aucun onglet (`DiagnosticInput` n'est construit que dans les tests) ; En cours (agent). E2 et E6 : En revue (agent neuf)
- 2026-12-18 19:20 — Lot 2 interrompu par la limite d'utilisation. Reprise : envoyer les corrections de E5 et E6 (notes du tableau), recevoir celles de E1, E2, E11 et les faire relire, relecture de E7, rapports de E3, E4, E8, E9, E10, E13 ; puis fusions, E12, push, build et installation. Rien n'est poussé ni installé
- 2026-12-18 22:15 — Lot 2 repris : les 12 agents continuent où ils s'étaient arrêtés ; corrections de E5 et E6 envoyées ; contrat GPU précisé (d1a2cd5)
- 2026-12-18 22:55 — Lot 2 : E3, E4, E13 écrites, en revue ; E11 corrigée, seconde relecture ; clippy strict passe sous Windows sur `lot1` (9b85d7c)
- 2026-12-18 23:04 — Lot 2 : E1 (4f8b811) et E11 (24a808c) fusionnées ; premières relectures rendues pour toutes les tâches écrites sauf E8
- 2026-12-19 03:36 — Lot 2 : E2, E3, E5, E6, E7, E9 fusionnées dans lot1 (clippy strict du projet entier propre). E8 en correction, E10 en relecture, E4 et E13 en correction. Les agents de code passent sur Sonnet à la demande de l'utilisateur
- 2026-12-19 — Lot 2 : E4, E8, E10, E13 fusionnées dans lot1 (10a4a08), clippy strict du projet entier propre. Restent : retouches mineures, E12 (documentation), revue d'ensemble, push, build, installation. Rien n'est poussé ni installé
- 2026-12-19 — Lot 2 terminé : 14 / 14 fusionnées (ba680e9), clippy strict propre, suite complète = uniquement les échecs connus de Windows ; poussé (lot1 et master) ; construit en release et installé sur ce PC (collecteur relancé, démarrage automatique et réglages intacts). Restent hors lot : courbes grisées pendant le glissement de la bande, jointure par numéro de processus réutilisé, marqueur de build dans le script d'installation, captures Linux à réenregistrer, code Linux non compilé ici
- 2026-12-19 — Lot 3 ajouté : étude de l'analyse IA, répartition calcul local / LLM, 10 tâches (P0 à P9) planifiées, P0 Prêt ; les autres attendent P0
- 2026-12-19 — P0 : Prêt → Fusionné (relecture high approuvée, fusion 8882116) ; P1 à P8 : Backlog → Prêt
- 2026-12-19 — P1 à P8 : Prêt → En cours (agent) (lancées en parallèle, Sonnet, effort par tâche). À prévoir après leur fusion : tâche P10 d'intégration (valeurs habituelles et incidents dans les dossiers IA, BaselineRefresh dans l'hôte de tâches, énergie dans les analyses différées)
- 2026-12-19 — P1 à P8 : En cours → Fusionné dans lot1 (a1ccc94 ; conflits de P2, P4, P5 résolus en gardant les deux côtés ; clippy strict propre ; un test du mode simple à mettre à jour). Reste : P10 (intégration) et correctifs mineurs, puis P9 (documentation)
- 2026-12-19 — P10 (intégration) et P11 (correctifs mineurs) ajoutées et lancées (Sonnet) ; P9 (documentation) après leur fusion
- 2026-12-20 — Lot 3 : P9 à P12 fusionnées ; trois relectures d'ensemble (vie privée, ressources, produit) ont demandé des changements → Q1 à Q3 puis Q4 (finitions et vérification complète) fusionnées dans lot1 (7e15620). Rien de poussé ni installé.
- 2026-12-22 — Lot 3b ajouté : l'IA interroge l'historique (demande de Jeremy) ; 10 tâches (R0 à R9) planifiées, R0 Prêt ; les autres attendent. Rien n'est codé ni lancé.
- 2026-12-22 — R0 : Prêt → En cours (agent) (Haiku medium)
- 2026-12-24 — R0 : En cours → Fusionné. Deux réglages `ai_history` déclarés hors de la page dans `settings_apply.rs` jusqu'à R7. Poussé sur master à la demande de Jeremy.
