# Stratégie qualité, sécurité et performance

S'applique à tous les lots. Pas de CI/CD : chaque garde-fou s'exécute **en local**, sur le PC Linux et
sur le PC Windows, via `cargo xtask check` (voir [BUILD.md](BUILD.md) une fois créé).

## 1. Développement piloté par les tests (TDD)

Cycle obligatoire pour chaque changement de comportement :

1. **Rouge** — écrire le test qui décrit le comportement attendu, l'exécuter, constater l'échec pour la
   bonne raison (pas une erreur de syntaxe). Commit `test: …`.
2. **Vert** — écrire le code minimal qui fait passer le test. Commit `feat: …` (ou `fix: …`).
3. **Refactor** — nettoyer, tests toujours verts. Commit `refactor: …` si utile.

Règles :
- Un correctif de bug commence par un test qui reproduit le bug.
- Un constat de sécurité est corrigé de la même façon : un test qui démontre la faille, puis le correctif.
- Le relecteur de chaque tâche vérifie dans `git log` que le commit `test:` précède le commit `feat:` et
  que les tests du commit `test:` échouaient (il les rejoue sur ce commit).
- Pas de test « décoratif » : chaque test vérifie une valeur précise (une assertion par comportement).
- Les dépendances lentes ou externes sont injectées (horloge, système de fichiers temporaire, serveur
  HTTP simulé, faux binaire `claude`, trousseau simulé, **variables d'environnement**, OS courant) pour
  que la suite reste rapide et déterministe. **Jamais de `std::env::set_var` / `remove_var`** (unsafe en
  édition 2024 et source de courses entre tests) : l'environnement est une fonction injectée, ou passé à un
  binaire enfant par `Command::env`.
- **Règle de fusion : `git merge --no-ff`, jamais de squash** (ni rebase-squash) des branches de tâche dans
  `lot1` : l'historique `test:` → `feat:` doit rester lisible, c'est la preuve du TDD.

## 2. Pyramide de tests

| Niveau | Cible | Outils | Exemples |
|---|---|---|---|
| **Unitaires** (la majorité) | Fonctions pures de `kernelpulse-core` et `kernelpulse-ai` | `#[test]` | règles d'anomalie, régression linéaire, agrégation, estimation de taille, masquage des secrets, parseurs `/proc`, parseurs de réponses IA |
| **Propriétés** | Invariants sur des entrées aléatoires | `proptest` | le masquage ne laisse jamais passer une valeur suivant `--password` ; agrégat `max ≥ moyenne` ; décodage IPC de données aléatoires sans panique ; la purge ne dépasse jamais le plafond |
| **Intégration** | Composants réels assemblés | `tests/` de chaque crate | SQLite sur fichier temporaire (migration, purge concurrente), IPC client ↔ serveur, collecteur `--once`, fournisseurs IA contre serveur simulé, CLI contre faux `claude` |
| **Interface** | Écrans egui sans fenêtre | `egui_kittest` | préréglage → champs mis à jour, champ de clé masqué, raison affichée pour une métrique indisponible ; **captures de référence de chaque écran, dans les deux thèmes**, comparées à chaque contrôle, refus de tout glyphe que la police ne sait pas dessiner ; **`contrast_ratios_meet_targets`** (ratio WCAG de chaque paire de jetons : texte ≥ 4,5, éléments graphiques ≥ 3) ; **`no_hardcoded_colors_outside_theme`** (aucune couleur codée en dur hors `ui/theme.rs`) |
| **Performance** | Budgets de ressources | `cargo xtask bench` | collecteur < 0,5 % CPU / < 25 Mo ; interface < 2 % / < 80 Mo ; réduite ≈ 0 % |
| **Manuel** | Ce qui dépend de l'OS réel | checklist [BUILD.md](BUILD.md) | autostart Windows, notifications, rendu, IA réelle |

**Règles des tests d'interface** : tous passent par la couture `App::new_for_test` (source de données figée, base SQLite temporaire, jamais les données réelles de l'utilisateur) avec **langue et thème figés** ; les **captures sont rangées par OS** (`tests/snapshots/linux/`, `tests/snapshots/windows/`) car le rendu diffère d'un système à l'autre ; elles exigent un adaptateur wgpu (sous Linux sans GPU : Mesa **lavapipe**, `mesa-vulkan-drivers`) ; les références Windows sont enregistrées sur le PC Windows (`UPDATE_SNAPSHOTS=1`).

**Couverture** : `cargo llvm-cov` ≥ 80 % des lignes sur `kernelpulse-core` et `kernelpulse-ai` (bloquant dans
`cargo xtask check`). L'interface est couverte par les tests egui_kittest des comportements, sans seuil.

## 3. Sécurité

### Modèle de menace (résumé)

| Actif | Menace | Mesure | Vérification |
|---|---|---|---|
| Clés API | Fuite sur disque, dans les logs, dans un message d'erreur | Trousseau du système, jamais sérialisées, effacées du champ après saisie | tests `settings_json_never_contains_key`, `key_never_in_error_messages`, `key_not_kept_in_ui_state_after_save` |
| Données des processus envoyées à l'IA | Fuite de secrets présents dans les lignes de commande | Masquage + dossier visible + envoi sur clic uniquement ; environnement jamais envoyé | tests de `redact` + proptest |
| Exécution de `claude` | Injection de commande, outil qui agit sur le PC | `Command` avec tableau d'arguments, dossier sur l'entrée standard, aucun outil autorisé, délai | tests `prompt_sent_on_stdin_not_args`, `cli_runs_with_no_tools`, `no_shell_invocation` |
| Canal IPC | Un autre utilisateur lit les données ou pilote le collecteur | Socket 0600 dans le dossier d'exécution utilisateur ; tube nommé limité à l'utilisateur ; taille de trame bornée ; décodage robuste | tests `socket_permissions_owner_only`, `oversized_frame_rejected`, `decode_garbage_never_panics` |
| Base SQLite | Injection SQL, lecture par un autre utilisateur | Requêtes paramétrées uniquement ; fichier dans le dossier de données utilisateur | relecture + test des droits du fichier |
| Actions sur les processus | Erreur de cible (mauvais PID) | Confirmation ; vérification que le PID correspond toujours au même processus (date de démarrage) | test dédié au lot concerné |
| Dépendances | Vulnérabilité connue, licence incompatible, crate abandonnée | `cargo audit`, `cargo deny` (licences, doublons, sources), dépendances minimales | `cargo xtask check` |
| Dépôt GitHub | Secret commité | `gitleaks detect` avant chaque push | T27, hook pre-push |

### Outils (tous locaux)

- `cargo audit` — vulnérabilités connues (base RustSec).
- `cargo deny check` — licences autorisées (MIT, Apache-2.0, BSD, ISC, Zlib, Unicode, plus des
  **exceptions par crate documentées** pour ce que l'arbre réel contient : MPL-2.0, OFL-1.1 / UFL-1.0 pour
  les polices d'egui, CDLA-Permissive-2.0 pour `webpki-roots`), sources crates.io uniquement, doublons
  signalés (avertissement). `cargo audit` et `cargo deny check advisories` ont besoin du réseau (base
  RustSec) : `cargo xtask check --offline` les ignore explicitement.
- `cargo clippy -- -D warnings` + lints `unsafe` : `kernelpulse-core` a `#![deny(unsafe_code)]` et un seul
  `#[allow(unsafe_code)] mod platform` ; les autres crates ont `#![forbid(unsafe_code)]` (un `forbid` ne peut
  pas être assoupli plus tard).
- **Vérification croisée Windows** : `cargo check --workspace --target x86_64-pc-windows-gnu` (prérequis :
  `rustup target add x86_64-pc-windows-gnu`, `mingw-w64`) ; elle attrape les erreurs de compilation Windows
  sans PC Windows, mais **ne remplace pas** les tests manuels (T26) ; ignorée avec un message explicite si
  la cible manque.
- `gitleaks` — recherche de secrets avant publication.
- Skill **`spoon-audit-security`** à la fin de chaque lot : orchestre l'audit des dépendances, l'analyse
  statique, la recherche de secrets et la revue des zones sensibles ; produit un rapport et des correctifs.
- Fuzzing (`cargo fuzz`, Linux) des parseurs `/proc` et du décodage IPC : prévu au lot 2.

## 4. Performance (priorité permanente)

- Chaque tâche touchant la collecte ou l'interface joint une mesure `cargo xtask bench` à sa relecture.
- Budgets bloquants pour la fin de lot (voir plan, Global Constraints) ; un dépassement se traite comme
  un bug : test (bench) qui échoue, puis correction.
- Fonctionnalités coûteuses : uniquement à la demande, ou désactivables.
- Mesure de référence avant lot 1 : interface + collecte intégrée ≈ 7 % CPU, ≈ 125 Mo (Ubuntu, release).

## 5. Revue de code

| Moment | Relecteur | Contrôles |
|---|---|---|
| Fin de chaque tâche | Agent neuf (Sonnet medium ; Opus medium pour les tâches Opus) | Conformité à la tâche et aux interfaces, preuve TDD, lisibilité, absence de code mort, mesure de performance si concernée |
| Fusion dans `lot1` | Moi | `cargo xtask check` vert après fusion, conflits résolus |
| Fin de lot | Opus high (revue globale) + audit sécurité | Cohérence inter-crates, dette, sécurité, budgets |
| Avant publication | Vous | Tests manuels Windows, IA réelle, validation fonctionnelle |

## 6. Langues

- Code entièrement en anglais (identifiants, commentaires, logs, erreurs, commits).
- Documentation en anglais (`nom.md`) et en français (`nom.fr.md`), **même nom de base**, synchronisées ;
  toute modification d'un document met à jour les deux versions dans le même commit. **Exclus de la règle :
  `docs/superpowers/**`** (plans d'implémentation, en français pour leurs exécutants).

## 7. Porte de qualité `cargo xtask check`

Ordre (arrêt au premier échec) : contrôle documentation bilingue (hors `docs/superpowers/**`) → `fmt --check` →
`clippy -D warnings` → **vérification croisée Windows** (`cargo check --target x86_64-pc-windows-gnu`) →
`test --workspace` → `deny check` → `audit` (ces deux dernières ignorées par `--offline`) → `llvm-cov`
(≥ 80 %, hors `--fast`). À lancer avant chaque commit `feat:` et
avant chaque push, sur Linux et sur Windows. Un hook `pre-push` optionnel l'exécute automatiquement.
