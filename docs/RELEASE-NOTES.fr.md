[English](RELEASE-NOTES.md) | Français

# Notes de version

KernelPulse est en **pré-version 0.2.0** : aucun programme prêt à l'emploi n'est publié, il se compile depuis les sources ([guide de compilation](BUILD.fr.md)). Ce qui suit est classé du plus récent au plus ancien.

## 20 au 22 décembre 2026 : comprendre une alerte

### Depuis l'alerte
- **« Expliquer cette alerte »** sur chaque alerte, en mode simple comme dans l'onglet Problèmes. Un dossier est préparé ; **rien n'est envoyé avant votre clic sur « Analyser »**.
- L'alerte s'explique même quand le processus a disparu : le dossier est reconstruit depuis l'historique, avec les lignes de commande masquées.
- **« Faire le point »** sur une période donne un rapport sur la machine ; chaque programme a aussi un dossier complet (instances, éditeur, niveau habituel, tendance).

### Ce qui est calculé sur votre ordinateur, sans IA
- **Niveau habituel** de chaque programme (CPU et mémoire), dès que 4 heures d'historique existent.
- **Mémoire qui monte lentement**, à partir de 3 jours d'historique.
- **Tri des alertes** : une alerte restée dans l'habituel de ce programme passe en « Information », avec la raison à l'écran. Elle n'est jamais cachée, et les alertes critiques ne sont jamais abaissées.
- **Incidents** : les alertes proches d'un même programme sont regroupées.

### Analyses IA et tâches de fond
- Effort et modèle réglables par type d'analyse.
- **Analyses différées** (« Envoyer plus tard » : quand l'ordinateur est inactif ou à une heure choisie, sur secteur seulement si vous le voulez). Le dossier reste celui que vous avez vu.
- Les calculs longs sont des tâches que l'on peut suspendre, reprendre ou annuler.

### Icône et confidentialité
- Le logo de KernelPulse est l'icône des deux programmes, de la fenêtre, du raccourci du menu Démarrer et de la liste des applications installées.
- Les dossiers envoyés à une IA masquent les valeurs qui désignent l'utilisateur, y compris dans les chemins Windows.

### Correction
- La fenêtre de confirmation (Tuer, Terminer…) montre son titre en entier et prend la taille de son contenu.

## 18 décembre 2026 : un mode simple plus lisible

- **Période affichée** au choix (5 minutes à 30 jours), la même dans toutes les vues, avec une bande d'aperçu pour la déplacer.
- Liste des applications : tri par colonne, clic sur toute la ligne, menu par ligne, petites courbes, connexions et icônes caméra, microphone et localisation.
- Fiche d'application en langage clair.
- **GPU** par processus, en direct.
- Réglages appliqués tout de suite, rangés en cartes avec une partie simple et une partie avancée.
- Analyse IA en un clic : une fiche courte, puis une conversation.
- Onglet **Diagnostic** (mode Avancé).
- Bouton « Démarrer le collecteur » quand il est arrêté ; le collecteur note pourquoi il s'arrête.
- Scripts d'installation et de désinstallation propres (Windows et Linux).

### Corrections
- « Ignorer à l'avenir » ne fait plus réapparaître aussitôt l'alerte, y compris dans les alertes groupées.
- Un fichier de réglages illisible n'est plus écrasé par les valeurs par défaut ; un fichier avec marque d'ordre des octets est lu.
- Le thème choisi s'applique au clic.

## 13 décembre 2026 : moins de bruit, plus d'aide

- Alertes regroupées par programme ; réglages de notification (préréglages, par type, mise en sourdine).
- Aide (F1), aide contextuelle et visite guidée.
- Écritures disque réduites : les mesures sont écrites par lots, avec un délai réglable.
- Bouton « Tuer » sur les lignes, avec confirmation et nombre de sous-processus.

## 6 au 11 décembre 2026 : première version complète

- Collecteur sans fenêtre et historique local SQLite, avec durées de conservation réglables.
- Modes Simple et Avancé, en français et en anglais, thème sombre ou clair.
- Alertes de nouvelle application, d'usurpation d'un programme système et de problèmes (CPU soutenu, mémoire, fuite, zombie, boucle de redémarrage…).
- Actions sur les processus, toutes avec confirmation.
- Analyse IA facultative : API Claude, API Gemini ou Claude Code.

## Limites connues

- KernelPulse **n'est pas un antivirus** : gardez le vôtre activé.
- Les objectifs de consommation (CPU, mémoire) **ne sont pas tenus** : ils ont été mesurés sous Linux seulement ([mesures](perf/2026-lot1-linux.fr.md)).
- Windows : compilé et utilisé sous Windows 11 (ARM64) ; la [liste de contrôle](BUILD.fr.md) n'est pas terminée. Le code Linux récent n'a pas été compilé sur la machine qui l'a écrit.
- Les binaires ne sont pas signés.
