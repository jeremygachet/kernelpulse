# Journal de revue des dépendances

Chaque entrée de `[workspace.dependencies]` du `Cargo.toml` racine a une ligne ci-dessous. `cargo xtask check` (étape 9) échoue quand une dépendance déclarée manque au tableau, et quand `Cargo.lock` n'est pas suivi par git.

Lecture : la version est celle verrouillée dans `Cargo.lock` ; la licence est celle indiquée par `cargo metadata` (les exceptions de `deny.toml` s'appliquent en plus) ; la date de publication vient de crates.io. La colonne `unsafe` consigne ce que l'on sait de la documentation et de la réputation de la crate, ce n'est pas un audit ligne à ligne. `cargo deny` et `cargo audit` couvrent les licences et les avis de sécurité.

**Ajouter une dépendance :** ajouter sa ligne dans le même changement, avec une justification d'une ligne, puis lancer `cargo xtask check`.

| Crate | Version | Raison d'être | Licence | Dernière publication | `unsafe` connu | Décision |
|---|---|---|---|---|---|---|
| kernelpulse-core | path | Bibliothèque centrale : modèle de collecte, stockage, couche plateforme | Apache-2.0 | internal | only in `platform` (by rule) | Interne |
| kernelpulse-ai | path | Bibliothèque cliente d'analyse IA | Apache-2.0 | internal | none (forbidden) | Interne |
| kernelpulse-collector | path | Collecteur en arrière-plan (session) | Apache-2.0 | internal | none (forbidden) | Interne |
| eframe | 0.38.0 | Cadre applicatif (fenêtre, boucle d'événements, persistance) | MIT OR Apache-2.0 | 2026-12-01 | yes (windowing and GPU glue) | Conservée |
| winit | 0.30.13 | Fenêtrage, activé pour la barre de titre côté client sous Linux | Apache-2.0 | 2026-03-02 | yes (platform FFI) | Conservée |
| egui_extras | 0.38.0 | Tableaux et chargeurs d'images pour egui | MIT OR Apache-2.0 | 2026-12-01 | none known | Conservée |
| image | 0.25.10 | Décodage PNG des icônes | MIT OR Apache-2.0 | 2026-03-10 | limited (pixel buffers) | Conservée |
| egui_plot | 0.39.0 | Graphiques | MIT OR Apache-2.0 | 2026-12-01 | none known | Conservée |
| egui-phosphor | 0.15.0 | Police d'icônes | MIT OR Apache-2.0 | 2026-12-03 | none known | Conservée |
| phf | 0.14.0 | Tables de hachage parfaites à la compilation (tables statiques) | MIT | 2026-06-21 | none known | Conservée |
| sys-locale | 0.3.2 | Détecte la langue du système pour l'interface bilingue | MIT OR Apache-2.0 | 2024-11-01 | yes (OS API calls) | Conservée |
| sysinfo | 0.40.5 | Collecte des métriques processus et système | MIT | 2026-11-30 | yes (OS API calls) | Conservée |
| rusqlite | 0.43.0 | Stockage SQLite (bibliothèque embarquée) | MIT | 2026-11-15 | yes (FFI to bundled SQLite) | Conservée |
| directories | 6.0.0 | Dossiers de données et de configuration par utilisateur | MIT OR Apache-2.0 | 2025-01-12 | none known | Conservée |
| jiff | 1.1.0 | Fuseau horaire local et formatage des horodatages (remplace chrono, non maintenu, RUSTSEC-2026-0543 ; déjà dans l'arbre via env_logger ; ses crates de base IANA propres à Windows, jiff-tzdb et jiff-tzdb-platform, viennent avec) | Unlicense OR MIT | 2026-12-02 | limited | Conservée |
| serde | 1.0.229 | Cadre de sérialisation | MIT OR Apache-2.0 | 2026-07-18 | limited | Conservée |
| serde_json | 1.0.157 | JSON pour les réglages et les échanges IA | MIT OR Apache-2.0 | 2026-12-07 | limited | Conservée |
| postcard | 1.2.0 | Format binaire compact pour l'IPC du collecteur | MIT OR Apache-2.0 | 2026-11-21 | none known | Conservée |
| anyhow | 1.0.105 | Gestion d'erreurs applicative | MIT OR Apache-2.0 | 2026-11-23 | limited | Conservée |
| thiserror | 2.0.21 | Erreurs typées des bibliothèques | MIT OR Apache-2.0 | 2026-09-23 | none known | Conservée |
| log | 0.4.35 | Façade de journalisation | MIT OR Apache-2.0 | 2026-10-30 | limited | Conservée |
| env_logger | 0.11.12 | Implémentation de la journalisation | MIT OR Apache-2.0 | 2026-11-20 | none known | Conservée |
| ureq | 3.6.0 | Client HTTPS synchrone pour les fournisseurs d'IA (rustls, sans runtime asynchrone) | MIT OR Apache-2.0 | 2026-12-05 | limited | Conservée |
| keyring | 4.2.0 | Clés d'API dans le coffre de secrets de l'OS | MIT OR Apache-2.0 | 2026-08-29 | yes (OS store bindings) | Conservée |
| interprocess | 2.4.11 | IPC local entre l'interface et le collecteur | 0BSD OR Apache-2.0 | 2026-11-30 | yes (OS IPC primitives) | Conservée |
| sha2 | 0.11.3 | Hachage SHA-256 (identité des binaires, sommes de contrôle des versions) | MIT OR Apache-2.0 | 2026-11-30 | yes (CPU intrinsics) | Conservée |
| notify-rust | 4.19.0 | Notifications de bureau depuis le collecteur | MIT OR Apache-2.0 | 2026-11-08 | limited | Conservée |
| auto-launch | 0.6.1 | Démarrage automatique à l'ouverture de session | MIT | 2026-12-04 | limited | Conservée |
| libc | 0.2.191 | Liaisons de la plateforme Linux | MIT OR Apache-2.0 | 2026-10-16 | yes (raw FFI declarations) | Conservée |
| windows-sys | 0.61.2 | Liaisons de la plateforme Windows | MIT OR Apache-2.0 | 2025-10-06 | yes (raw FFI declarations) | Conservée |
| walkdir | 2.5.1 | Parcours de dossiers (xtask) | Unlicense/MIT | 2026-11-21 | none known | Conservée |
| regex | 1.13.2 | Expressions régulières (xtask) | MIT OR Apache-2.0 | 2026-11-18 | limited | Conservée |
| egui_kittest | 0.38.0 | Tests et captures de l'interface (développement uniquement) | MIT OR Apache-2.0 | 2026-12-01 | none known | Conservée |
| proptest | 1.12.0 | Tests à base de propriétés (développement uniquement) | MIT OR Apache-2.0 | 2026-10-10 | none known | Conservée |
| tempfile | 3.27.0 | Dossiers temporaires pour les tests et xtask | MIT OR Apache-2.0 | 2026-03-11 | limited | Conservée |
