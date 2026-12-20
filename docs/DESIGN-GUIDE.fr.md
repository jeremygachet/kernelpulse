[English](DESIGN-GUIDE.md) | Français

# Charte graphique — KernelPulse

*Version 1 — 6 décembre 2026. Version anglaise : `DESIGN-GUIDE.md` (tâche T00b).*
*Recommandations établies à partir des règles par défaut du skill UI/UX (accessibilité, contraste,
typographie, graphiques) ; la base de données du skill n'a pas pu être chargée.*

## 1. Principes

1. **Clair avant d'être complet** — en mode simple, une phrase compréhensible vaut mieux qu'un chiffre.
2. **Jamais la couleur seule** — chaque état (impact, gravité, signature) a aussi une icône et un mot.
3. **Léger par construction** — aucune animation continue (elle forcerait des redessins et coûterait du
   CPU), pas d'image décorative, deux polices au maximum, sous-ensemble Latin uniquement.
4. **Deux densités, un seul langage** — mode simple aéré, mode avancé dense, mêmes couleurs et icônes.
5. **Bilingue sans casse** — prévoir +30 % de longueur pour le français ; aucun libellé à largeur fixe.

## 2. Identité

- **Nom :** KernelPulse — « le pouls du noyau ».
- **Logo :** carré arrondi (rayon 22 %) fond *Encre* `#0F1419`, traversé d'une ligne de pouls (tracé
  d'électrocardiogramme : plat, pic haut, creux, pic moyen, plat) en *Pulse* `#2DD4BF`, trait 2,5 px à
  48 px. Versions : couleur, monochrome clair, monochrome sombre ; taille minimale 16 px (le tracé se
  simplifie à un seul pic).
- **Où vit le logo (version couleur, H13) :** `scripts/generate-icons.py` le dessine à partir des valeurs
  ci-dessus (bibliothèque standard de Python seule) et écrit `crates/kernelpulse/assets/kernelpulse.ico`
  (16 à 256 px) et `assets/icon-256.png` (icône de fenêtre) ; pour changer le dessin, le modifier là et lancer
  `python scripts/generate-icons.py`. L'`.ico` entre dans les deux exécutables comme ressource Windows
  (`assets/*.rc`, compilés en `.res` avec `llvm-rc`, liés par le `build.rs` de chaque crate ; commande dans le
  `.rc`), le raccourci et l'entrée « Applications installées » pointent sur l'icône de `kernelpulse.exe`
  installé.
- **Logotype :** « Kernel » en graisse normale couleur texte + « Pulse » en demi-gras couleur *Pulse*.
- **Ton :** direct, rassurant, sans jargon en mode simple (« Firefox ralentit votre PC depuis 10 min »),
  précis en mode avancé (« firefox · 62,4 % CPU · 1,2 Gio »).

## 3. Couleurs

Toutes les couleurs sont des **jetons** (`theme::tokens`), jamais des valeurs écrites dans les écrans.
Contraste visé : ≥ 4,5:1 pour le texte, ≥ 3:1 pour les éléments graphiques et les bordures utiles.

### Neutres

| Jeton | Sombre (défaut) | Clair | Usage |
|---|---|---|---|
| `bg` | `#0F1419` | `#F7F9FB` | fond de fenêtre |
| `surface` | `#171D24` | `#FFFFFF` | panneaux, cartes |
| `surface_alt` | `#1F2731` | `#EEF2F6` | lignes alternées, champs |
| `border` | `#2A3441` | `#D5DCE3` | séparateurs décoratifs (exemptés de la règle 3:1) |
| `border_strong` | `#66758A` | `#76828F` | contour des contrôles, boutons, champs (≥ 3:1 sur chaque surface) |
| `text` | `#E6EDF3` | `#12181F` | texte principal |
| `text_muted` | `#9AA7B4` | `#5B6875` | texte secondaire (≥ 4,5:1 sur `surface`) |

### Marque et interaction

| Jeton | Sombre | Clair | Usage |
|---|---|---|---|
| `accent` (*Pulse*) | `#2DD4BF` | `#0F766E` | bouton principal, onglet actif, focus, sélection |
| `on_accent` | `#04201C` | `#FFFFFF` | texte sur `accent` |
| `selection` | `accent` à 16 % | `accent` à 12 % | fond de ligne sélectionnée + barre gauche 3 px `accent` |
| `focus_ring` | `accent`, 2 px, décalé de 2 px | idem | navigation clavier, toujours visible |

### Sémantique (gravité, impact, état)

| Sens | Jeton | Sombre (texte / fond) | Clair (texte / fond) | Icône | Mots FR / EN |
|---|---|---|---|---|---|
| Normal / impact faible | `ok` | `#4ADE80` / `#4ADE80` 14 % | `#137A38` / `#DCFCE7` | cercle coché | Faible / Low |
| Info | `info` | `#60A5FA` / 14 % | `#1D4ED8` / `#DBEAFE` | « i » cerclé | Info |
| Attention / impact moyen | `warn` | `#FBBF24` / 14 % | `#AB4D07` / `#FEF3C7` | triangle | Moyen, Attention / Medium, Warning |
| Critique / impact élevé | `crit` | `#FB7C7C` / 14 % | `#B91C1C` / `#FEE2E2` | octogone | Élevé, Critique / High, Critical |
| Vérifié (signature) | `ok` | | | bouclier coché | Vérifié / Verified |
| Non signé | `warn` | | | bouclier barré | Non signé / Unsigned |

Les jauges CPU / mémoire du mode avancé suivent la même échelle : < 50 % `ok`, 50–80 % `warn`, > 80 % `crit`.

### Séries de graphiques (distinctes des couleurs sémantiques)

| Série | Sombre | Clair | Trait |
|---|---|---|---|
| CPU | `#2DD4BF` | `#0F766E` | plein |
| Mémoire | `#A78BFA` | `#6D28D9` | plein |
| Disque | `#F472B6` | `#BE185D` | tirets longs |
| Réseau | `#38BDF8` | `#0369A1` | tirets courts |
| GPU | `#A3E635` | `#4D7C0F` | pointillés |
| Inactivité utilisateur | bandes `text_muted` à 8 % (réservé : la ligne de temps ne les trace pas encore) | idem | zone hachurée |

Les styles de trait différents garantissent la lecture sans la couleur (daltonisme, impression).

## 4. Typographie

| Rôle | Police | Taille | Graisse |
|---|---|---|---|
| Titre d'écran | Inter | 22 px | demi-gras |
| Titre de section | Inter | 17 px | demi-gras |
| Corps (mode simple) | Inter | 15 px | normale |
| Corps (mode avancé) | Inter | 13 px | normale |
| Libellé secondaire | Inter | 12 px (minimum absolu) | normale |
| Chiffres, PID, tailles, table avancée | Hack (police mono fournie par egui) | 13 px | normale, chiffres tabulaires |

- **Inter** (licence OFL, libre) embarquée en **sous-ensemble Latin + Latin-1** (accents français), deux
  graisses seulement (≈ 180 Ko au total). Elle remplace la police par défaut d'egui, trop fine
  (Ubuntu Light) et moins lisible à petite taille.
- Interligne 1,4 ; jamais de texte en dessous de 12 px ; pas de capitales pour des phrases entières.
- Nombres : séparateurs selon la langue (`1 234,5` en français, `1,234.5` en anglais), unités binaires
  traduites (Mio / MiB).

## 5. Espacements, formes, densité

- **Grille de 4 px :** 4, 8, 12, 16, 24, 32.
- **Rayons :** 6 px (boutons, champs, badges), 10 px (cartes), 22 % (icône d'application).
- **Hauteur de ligne :** mode simple 44 px (zone cliquable confortable), mode avancé 20 px (densité htop).
- **Cibles cliquables :** deux tailles, selon le contrôle. Les boutons d'une ligne de la liste du mode simple (Tuer, le menu « ... ») et sa ligne d'en-têtes font 32 px (`TARGET` dans `ui/simple/app_list.rs`), et la ligne entière (44 px) est aussi une cible. Tous les autres contrôles, dans les deux modes, font au moins 24 × 24 px : les boutons réduits à une icône (`theme::icon_button`) et la hauteur minimale des contrôles standard (`theme::TARGET_SIZE`). 8 px entre deux cibles.
- **Élévation :** pas d'ombres portées (coût de rendu, style sobre) ; hiérarchie par `surface` / `surface_alt` / `border`.

## 6. Iconographie

- **Jeu unique : Phosphor Icons** (licence MIT, police d'icônes compatible egui), style « Regular »,
  sous-ensemble des ~40 icônes utilisées. **Aucun emoji** : ils ne s'affichent pas avec la police d'egui
  (constat du 6 décembre : carrés vides à la place de ⚙ ⏸ 🔎 🚀 💾).
- Taille 16 px (mode avancé) ou 20 px (mode simple), couleur du texte qui l'accompagne.
- Tout bouton composé d'une seule icône a une infobulle et un libellé accessible (lecteur d'écran via AccessKit).
- Icônes des applications : celles du système (exécutable Windows, thème Linux), dans un carré arrondi
  24 px ; à défaut, initiale de l'application sur fond `surface_alt`.

## 7. Composants

| Composant | Règle |
|---|---|
| Bouton principal | fond `accent`, texte `on_accent`, une seule par zone |
| Bouton secondaire | contour `border_strong`, texte `text` |
| Bouton destructeur (Fermer, Tuer) | texte `crit`, contour `crit` ; fond `crit` uniquement dans la fenêtre de confirmation |
| Badge d'impact / gravité | fond sémantique 14 %, texte sémantique, icône + mot |
| Jauge (mode avancé) | barre fine 8 px, **valeur écrite à droite de la barre, jamais par-dessus** (corrige le chevauchement constaté sur les captures) |
| Carte application (mode simple) | `surface`, rayon 10, padding 16 ; icône, nom, éditeur + badge de signature, impact, phrase de description |
| Fenêtre de confirmation | titre = verbe + objet (« Fermer Firefox ? ») ; nombre de processus concernés ; bouton destructeur à droite |
| Alerte (fil) | icône de gravité, phrase simple, heure relative, actions « Voir » et « Ignorer à l'avenir » |
| Notification système | titre ≤ 40 caractères, une phrase, aucune donnée sensible |
| Sélecteur de langue | « FR | EN » dans la barre du haut, segment actif en `accent` |
| Bascule de mode | « Simple | Avancé » dans la barre du haut, à côté de la langue |
| Bande d'aperçu de la période (toutes les vues) | à côté de la liste des périodes ; 26 px de haut, `surface_alt`, rayon 6 ; la courbe CPU système de tout l'historique en 1 px avec le style de la série CPU ; les heures de début et de fin en `text_muted` aux deux bouts ; la fenêtre affichée est un cadre rempli d'`accent` à 18 % et cerné de 2 px d'`accent`, déplacé en glissant son corps et redimensionné par ses bords (le curseur change en conséquence) ; un seul curseur pour les lecteurs d'écran, avec les touches du clavier dans son indication |
| Menu de ligne (liste simple) | le bouton « ... » (32 px) d'une ligne, ou un clic droit ; les mêmes entrées dans les deux : Tuer (destructeur), Priorité (Plus haute, Normale, Plus basse), Événements..., Détails..., Ouvrir l'emplacement du fichier ; une entrée inutilisable est grisée et dit pourquoi dans son info-bulle |
| Alerte abaissée | pastille Information plus la ligne « dans la plage habituelle du programme » (jamais une couleur seule), dans Problèmes, sur les cartes du mode Simple et sur les lignes de l'Historique ; visible par « Afficher les infos » ; une ligne au-dessus de la liste (Problèmes, mode Simple) dit combien ont été abaissées |
| Ligne d'incident (Problèmes, « Par incident ») | une ligne par incident : période, programmes (10 au plus), types, gravité la plus haute, nombre d'alertes, cause si connue (« probablement relancé par ... ») |
| Ligne de tâche (Diagnostic, « Tâches de fond ») | nom, pastille d'état (Planifiée, En attente avec sa raison, En cours, Suspendue, Terminée, Échouée, Annulée), progression, boutons Suspendre / Reprendre / Annuler (une tâche n'y est pas différable) ; une action indisponible est grisée ; un échec est une phrase simple avec la raison brute dans son info-bulle ; les analyses différées ne sont pas des tâches de cette liste |
| Envoyer plus tard (page IA) | bouton secondaire sur sa propre ligne sous Analyser ; ouvre un groupe sur place (pas une fenêtre) avec le déclencheur (maintenant, quand inactif, à telle heure) et « Sur secteur seulement », et liste les analyses différées ; la seule fenêtre est le dialogue d'une analyse manquée, qui demande « L'envoyer maintenant ? » et ne part jamais seule |
| Courbe d'aperçu (liste simple) | dans les colonnes CPU, Mémoire et Disque : une courbe de 14 px de haut, les dernières minutes (60 points au plus), tracée avec le style de trait et la couleur de la série (section 3) et une aire à 12 % ; la valeur actuelle est écrite dessous et mise en évidence (pastille `warn`) quand elle est élevée ; l'échelle a un plancher pour que le bruit près de zéro ne ressemble pas à une charge |

## 8. Graphiques

- Trait 1,5 px ; aire sous la courbe à 12 % d'opacité pour la série principale seulement.
- Grille horizontale discrète (`border` à 50 %), pas de grille verticale en mode simple.
- Axe horizontal en heures réelles (« 14:30 ») en mode simple, relatif (« -5 min ») en mode avancé.
- Légende toujours visible ; infobulle au survol avec valeur, heure et application responsable du pic.
- Ligne de temps (mode simple) : quatre panneaux empilés en petits multiples plutôt qu'un seul graphe
  surchargé (CPU, mémoire, disque ; le panneau réseau reste vide, « Aucune donnée enregistrée », tant
  qu'il n'y a pas d'historique réseau) ; les zones d'inactivité sont prévues hachurées mais pas encore
  tracées ; plage sélectionnée en `accent` à 12 %.
- Aucun graphe ne s'anime en continu : il se redessine seulement à l'arrivée d'un nouvel échantillon.

## 9. Mouvement

- Transitions de 120 à 150 ms (survol, dépliage) ; aucune animation en boucle ; option système
  « réduire les animations » respectée (aucune transition).

## 10. Accessibilité

- Contrastes du tableau §3 vérifiés par un test automatique (ratio calculé sur chaque paire de jetons).
  Les textes `ok` et `warn` du thème clair ont été légèrement assombris (`#15803D` → `#137A38`,
  `#B45309` → `#AB4D07`) pour atteindre aussi 4,5:1 sur `surface_alt` (lignes alternées). Le `crit` sombre est `#FB7C7C` et le fond de survol des contrôles est une teinte à 3 %
  en thème clair, pour que chaque couleur de texte atteigne aussi 4,5:1 sur `selection` et `hover`. Polices :
  Inter, avec Ubuntu Light en secours (latin, cyrillique, grec) ; les noms CJK ne sont pas couverts.
- Navigation complète au clavier : Tab, flèches dans les tables, Entrée pour ouvrir, Suppr pour fermer,
  Échap pour annuler ; focus toujours visible.
- Arborescence accessible (AccessKit, intégré à egui) : chaque contrôle a un nom.
- Taille de texte réglable (90 % à 150 %) dans les paramètres.

## 11. Mise en œuvre (pour le plan)

- Module `ui/theme.rs` : jetons sombre / clair, polices, icônes ; **aucune couleur codée en dur ailleurs**
  (test qui parcourt `ui/` et refuse `Color32::from_rgb` hors `theme.rs`).
- Thème par défaut : celui du système (clair / sombre), modifiable dans les paramètres.
- Captures de référence de chaque écran dans les deux thèmes et les deux langues.
