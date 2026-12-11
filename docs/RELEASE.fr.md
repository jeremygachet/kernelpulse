# Liste de contrôle d'une version

Il n'y a pas de CI : chaque version est compilée et vérifiée localement, sur les deux systèmes.

## Liste de contrôle

1. **Porte Windows.** Les budgets de ressources mesurés par le banc d'essai (tâche T26) doivent être tenus sous Windows. Sinon, **pas de version**.
2. `cargo xtask check` est vert sous Linux **et** sous Windows (aucune étape importante ignorée : la vérification croisée Windows, `cargo deny`, `cargo audit` et la couverture doivent avoir tourné).
3. `gitleaks` ne trouve aucun secret dans l'arborescence ni dans l'historique.
4. `cargo build --release --locked` sur chaque système ; copier les binaires dans un dossier vide par version.
5. `cargo xtask release-checksums <dossier>` écrit `<dossier>/SHA256SUMS`.
6. Publier les binaires **et** `SHA256SUMS` ensemble, et recopier les valeurs SHA-256 dans les notes de version.

## Vérifier un téléchargement

Linux, dans le dossier contenant les fichiers et `SHA256SUMS` :

```
sha256sum -c SHA256SUMS
```

Windows (PowerShell), comparer la sortie avec la ligne du fichier dans `SHA256SUMS` :

```
Get-FileHash .\kernelpulse.exe -Algorithm SHA256
```

## Signature de code des binaires Windows (étude)

La SignPath Foundation propose la signature de code gratuite pour les logiciels libres. Conditions d'éligibilité à vérifier auprès de la fondation avant de candidater : dépôt public, licence libre reconnue par l'OSI (le dépôt porte désormais Apache-2.0 ; point ouvert 10 du plan), projet publié et documenté, et la politique de signature de la fondation. Décision : à consigner ici une fois la réponse de la fondation reçue. D'ici là, les binaires Windows ne sont pas signés, et les sommes SHA-256 servent de contrôle d'intégrité.

## `cargo vet`

Évalué et **non adopté au lot 1** : le coût d'audit est élevé pour un arbre de dépendances de cette taille. Le [journal de revue des dépendances](security/DEPENDENCIES.fr.md), vérifié par `cargo xtask check`, le remplace, avec `cargo deny` et `cargo audit`. À reconsidérer au lot 2.

## Réglages du dépôt (faits par le propriétaire, aucune action ici)

La détection de secrets, la protection au push et la protection de branche sont configurées par le propriétaire du dépôt dans les réglages GitHub. Elles sont notées ici pour mémoire seulement.
