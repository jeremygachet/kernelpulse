[English](USER-GUIDE.md) | Français

# Guide d'utilisation de KernelPulse

KernelPulse montre ce que fait chaque programme de votre ordinateur, le nomme en langage clair et garde un historique local pour revenir sur ce qui s'est passé. Ce guide vous accompagne du premier lancement jusqu'aux réglages, et liste quoi essayer quand quelque chose ne marche pas.

> **KernelPulse n'est pas un antivirus.** Il observe l'activité de votre ordinateur et vous aide à la comprendre, mais il ne détecte pas, ne bloque pas et ne supprime pas les logiciels malveillants. Gardez votre antivirus activé.

## Démarrage rapide

KernelPulse se compose de deux programmes :

- **`kernelpulse-collector`** : un petit programme d'arrière-plan, sans fenêtre. Il mesure votre ordinateur toutes les quelques secondes, enregistre l'historique, détecte les problèmes et envoie les notifications du bureau. Il continue à travailler quand la fenêtre est fermée.
- **`kernelpulse`** : la fenêtre. Elle affiche la vue en direct et lit l'historique enregistré par le collecteur.

1. Lancez le collecteur avec votre session, une fois pour toutes : exécutez `kernelpulse-collector --install-autostart` dans un terminal. (`--autostart-status` dit s'il est installé, `--uninstall-autostart` le retire.) Sans collecteur, la fenêtre fonctionne mais rien n'est enregistré : un bandeau vous le dit.
2. Lancez `kernelpulse`. Au premier lancement, il affiche l'avis n'est pas un antivirus, puis propose une **visite guidée** d'environ deux minutes (« Faire la visite guidée (2 min) » / « Plus tard » / « Ne plus proposer »). Vous pouvez la rejouer à tout moment depuis le menu **Aide**.
3. Choisissez la langue (français ou anglais) et le mode (Simple ou Avancé) dans la barre du haut. Les deux se changent en un clic, quand vous voulez.

Appuyez sur `F1` à tout moment pour ouvrir l'aide. Les icônes `?` à côté des titres et des colonnes expliquent chaque partie de l'écran.

## Modes Simple et Avancé

- Le **mode Simple** sert à regarder votre ordinateur sans jargon. Une **ligne de temps** montre la dernière heure (processeur, mémoire, disque, réseau) : cliquez pour choisir un instant, glissez pour choisir une période, double-cliquez pour revenir à l'heure entière. En dessous, une ligne par **application** avec une fiche : ce que c'est, son éditeur et son **impact** (Faible, Moyen, Élevé). Un fil d'**alertes** liste ce qui demande votre attention, ou dit que rien n'en demande.
- Le **mode Avancé** est la vue complète : jauges du processeur par cœur, mémoire, swap, charge, durée de fonctionnement, **tableau des processus** triable, panneau de détails, vue Historique, onglet Problèmes, onglet Diagnostic et réglages. Il a des raccourcis clavier (voir plus bas).

Un impact élevé n'est pas un problème en soi : un jeu ou un export vidéo est fait pour consommer beaucoup. Si l'ordinateur semble lent, regardez d'abord les applications au plus fort impact.

## Lire le tableau des processus

Mode Avancé, onglet Processus. Une ligne par processus : PID, utilisateur, priorité (nice), état, processeur, mémoire, threads, lectures et écritures disque, durée, nom et ligne de commande. Cliquez sur un en-tête pour trier (`F6` inverse l'ordre), tapez dans le champ de recherche (`F3` ou `Ctrl+F`) pour filtrer, appuyez sur `F5` pour l'arbre parent / enfant. Chaque en-tête de colonne a une icône `?` qui l'explique. Sélectionnez une ligne pour voir son **panneau de détails**.

Les pastilles disent ce que l'on sait de l'éditeur d'un programme :

- **Vérifié** : le programme porte une signature d'éditeur valide. Cela ne garantit pas que le programme est sûr.
- **Packagé** : un gestionnaire de paquets de votre système possède le fichier.
- **Non signé** : aucune signature valide et aucun paquet ne le possède.
- **Inconnu** : KernelPulse n'a aucune information.

Les noms, chemins et lignes de commande viennent des programmes eux-mêmes. KernelPulse les affiche comme du texte brut, jamais comme des instructions, et masque les secrets (mots de passe, jetons) des lignes de commande avant de les enregistrer ou de les envoyer où que ce soit.

## Fermer un processus sans risque

Clic droit sur une ligne pour le menu d'actions, ou `Suppr` (terminer, demande polie) et `F9` (tuer, immédiat) dans l'onglet Processus. En mode Simple, chaque fiche d'application a un bouton Tuer.

- **Chaque action demande une confirmation** et dit ce qui va se passer. **Terminer** demande au programme de se fermer lui-même et lui laisse le temps d'enregistrer son travail ; **Tuer** l'arrête tout de suite et le travail non enregistré est perdu. Essayez d'abord Terminer.
- Les **programmes protégés** (programmes système essentiels) demandent de **taper leur nom** pour confirmer, afin qu'un clic malheureux ne puisse pas les arrêter.
- Avant d'agir, KernelPulse vérifie à nouveau que le numéro appartient toujours au même programme : un numéro réutilisé par un autre programme n'est jamais touché par erreur.
- Vous pouvez agir sur tout un arbre de processus ou sur toutes les instances d'un programme. Fermer un programme peut fermer ce qui en dépend : lisez la fenêtre de confirmation.

## Historique, rétention et écriture sur disque

Le collecteur enregistre l'historique dans une base locale (SQLite), dans votre dossier de données utilisateur. Rien n'est envoyé nulle part. En mode Avancé, la vue **Historique** montre les courbes, les plus gros consommateurs, le journal des démarrages et arrêts et les problèmes passés.

**Rétention.** Les réglages de rétention choisissent combien de temps chaque type de donnée est gardé (préréglages Léger, Standard, Long terme, ou durées personnalisées) et un **plafond de taille**. Le détail ancien est agrégé progressivement (brut, par minute, par heure). « Purger maintenant » applique tout de suite les durées et le plafond ; c'est irréversible.

**Écriture sur disque.** Pour ménager votre disque, le collecteur n'écrit pas chaque mesure aussitôt : il les garde en mémoire et les écrit ensemble, en une seule opération tout ou rien, à chaque **délai d'écriture**. La section « Écriture sur disque » des réglages de rétention permet de choisir :

| Préréglage | Délai d'écriture |
|---|---|
| Temps réel | 30 s |
| Équilibré (par défaut) | 5 min |
| Économie de disque | 15 min |
| Personnalisé | 30 s à 60 min |

Plus le délai est long, moins le disque travaille. La section affiche une estimation des écritures par jour, le nombre de mesures en attente et l'heure de la prochaine écriture. **Écrire maintenant** écrit aussitôt. Le changement s'applique sans redémarrer le collecteur. Si une écriture échoue (disque plein, base verrouillée), les mesures restent en mémoire et le collecteur réessaie seul ; s'il n'y arrive pas, les plus anciennes sont abandonnées, comptées et signalées.

Ce que cela change pour vous :

- **Perte maximale en cas de plantage : un délai d'écriture.** Après un arrêt brutal (coupure de courant, `kill -9`, plantage), jusqu'à un délai d'écriture d'historique peut manquer : jusqu'à 5 minutes avec le réglage par défaut. Un arrêt normal (fermeture de session, redémarrage, Ctrl+C, `kill`) écrit tout avant de s'arrêter.
- **Les listes de l'Historique, la ligne de temps du mode Simple et l'analyse IA lisent la base** : elles peuvent avoir jusqu'à un délai d'écriture de retard sur ce qui vient de se passer. La vue Historique le dit. Les courbes de l'historique montrent aussi les mesures encore en mémoire : elles sont à jour.
- **Les notifications et les alertes ne sont pas retardées.** Seul l'enregistrement attend.

## Problèmes et « Ignorer à l'avenir »

L'onglet Problèmes (et le fil d'alertes du mode Simple) liste ce qui a semblé inhabituel : un programme qui consomme beaucoup de processeur ou de mémoire longtemps, une mémoire qui grossit sans cesse, un processus bloqué ou zombie, une forte activité disque, un programme qui redémarre en boucle, un programme qui lance beaucoup de sous-processus, un programme vu pour la première fois sur cet ordinateur, ou un programme qui porte le nom d'un programme connu mais ne s'exécute pas depuis son emplacement habituel ou n'est pas signé par son éditeur habituel. L'icône `?` de chaque problème donne la règle et son seuil, et ce qu'il faut faire.

Une alerte est une piste, pas un verdict : elle ne veut pas dire qu'un programme est nuisible, et l'absence d'alerte ne veut pas dire qu'il ne l'est pas. En cas de doute sur un programme, **analysez-le avec votre antivirus**.

**Ignorer à l'avenir** arrête les alertes pour un programme que vous connaissez et en qui vous avez confiance. La règle est liée à l'**emplacement du programme et à son éditeur** (ou à son empreinte), pas au nom seul : un autre programme qui porte simplement le même nom est toujours signalé. Les règles d'exception sont conservées dans les réglages.

Les notifications du bureau se règlent ou se désactivent dans les réglages. Elles sont envoyées par le collecteur, ne contiennent jamais de ligne de commande et sont limitées à une par programme toutes les 15 minutes.

## Analyse IA

KernelPulse peut demander à une IA d'expliquer un processus. C'est facultatif et jamais automatique.

- **Fournisseurs** : l'API Claude, l'API Gemini (chacune demande une clé d'API) ou Claude Code (utilise l'outil en ligne de commande `claude` installé sur votre ordinateur). Choisissez-en un dans Réglages, « Analyse IA ».
- **Clés** : la clé d'API est conservée dans le trousseau de clés de votre système. Elle n'est jamais écrite dans un fichier, dans l'historique ni dans un journal. Les variables d'environnement `ANTHROPIC_API_KEY` et `GEMINI_API_KEY` ne servent que si aucune clé n'est enregistrée.
- **Vie privée** : rien n'est envoyé avant que vous cliquiez sur « Envoyer pour analyse ». Avant cela, vous préparez un **dossier** que vous pouvez lire : c'est exactement ce qui est envoyé, avec les secrets des lignes de commande et les noms d'utilisateur masqués. Les noms et chemins de processus sont traités comme du texte non fiable, pas comme des instructions. Le dossier est construit depuis la base d'historique : il peut avoir jusqu'à un délai d'écriture de retard.
- **Limites** : l'IA peut se tromper. Prenez sa réponse pour un avis à vérifier. Ne désactivez jamais une protection sur la seule foi de cette analyse ; aucun bouton n'est généré à partir d'un rapport.

## Raccourcis clavier

La liste vient de la même table que la barre d'état et la fiche d'aide (`F1`).

| Touche | Action | Où |
|---|---|---|
| `F1` | Ouvrir l'aide | Partout |
| `Échap` | Fermer l'aide | Quand l'aide est ouverte |
| `F3` | Rechercher | Mode avancé |
| `Ctrl+F` | Rechercher | Mode avancé |
| `F5` | Arbre | Mode avancé |
| `F6` | Inverser le tri | Mode avancé |
| `Suppr` | Terminer (fermer le processus sélectionné) | Onglet Processus |
| `F9` | Tuer (arrêter le processus sélectionné tout de suite) | Onglet Processus |
| `Entrée` | Étape suivante de la visite | Pendant la visite guidée |
| `Flèche droite` | Étape suivante de la visite | Pendant la visite guidée |
| `Flèche gauche` | Étape précédente de la visite | Pendant la visite guidée |
| `Échap` | Quitter la visite | Pendant la visite guidée |

`Suppr` et `F9` sont ignorées quand vous tapez dans un champ de texte.

## Ligne de commande

Les deux programmes répondent à `--help` (`-h`) et `--version` (`-V`) ; l'aide est écrite dans la langue de votre système.

| Programme | Option | Effet |
|---|---|---|
| `kernelpulse` | `--help`, `--version` | Afficher l'aide ou la version, puis quitter. |
| `kernelpulse-collector` | `--foreground` | Rester attaché au terminal (Linux : journal sur stderr). |
| `kernelpulse-collector` | `--once` | Prendre un échantillon, l'écrire dans l'historique et quitter. |
| `kernelpulse-collector` | `--install-autostart` | Démarrer avec votre session (refusé depuis un dossier temporaire ou de téléchargements). |
| `kernelpulse-collector` | `--uninstall-autostart` | Supprimer le démarrage automatique. |
| `kernelpulse-collector` | `--autostart-status` | Dire si le démarrage automatique est installé et si le binaire est inchangé. |
| `kernelpulse-collector` | `--help`, `--version` | Afficher l'aide ou la version, puis quitter. |

Une option inconnue affiche l'aide et se termine par une erreur.

## FAQ

**Mes données sont-elles envoyées quelque part ?** Non. L'historique reste dans une base locale que seul votre utilisateur peut lire. La seule chose qui puisse quitter votre ordinateur est un dossier IA que vous lisez et envoyez vous-même.

**Ralentit-il mon ordinateur ?** Il est conçu pour être léger : le collecteur échantillonne lentement et regroupe ses écritures. Les chiffres mesurés et l'état des budgets sont dans le README.

**Un programme « Vérifié » est-il sûr ?** Pas forcément. La pastille dit seulement que la signature de l'éditeur est valide.

**Pourquoi l'historique est-il vide ?** Le collecteur ne tourne probablement pas. La fenêtre le dit et explique comment le lancer (`kernelpulse-collector --install-autostart`).

**Puis-je perdre de l'historique ?** Après un arrêt brutal, jusqu'à un délai d'écriture (5 minutes par défaut). Vous pouvez réduire ce délai dans les réglages, au prix de plus d'écritures sur disque.

**Où sont mes données ?** Dans le dossier de données utilisateur de votre système (la base d'historique et le journal du collecteur) et le dossier de configuration (les réglages). Les supprimer remet KernelPulse à zéro.

## Dépannage

- **Bandeau disant que le collecteur est absent** : lancez-le avec `kernelpulse-collector --install-autostart`, puis fermez et rouvrez votre session, ou exécutez une fois `kernelpulse-collector`.
- **Bandeau « Le collecteur en cours d'exécution est d'une autre version de KernelPulse : mode local, courbes d'historique issues de la base seule. » (versions différentes)** : la fenêtre et le collecteur doivent être de la même version. Redémarrez le collecteur : fermez votre session et rouvrez-la, ou arrêtez `kernelpulse-collector` et relancez-le. En attendant, la fenêtre fonctionne seule et les courbes viennent de la base uniquement.
- **Bandeau disant que le collecteur est refusé comme programme inattendu** : un autre programme répond là où le collecteur devrait. Fermez-le, ou réinstallez KernelPulse depuis sa page officielle, puis relancez KernelPulse.
- **Un processus ne se ferme pas** : vous n'avez peut-être pas les droits (programme d'un autre utilisateur ou du système). La confirmation ou la fenêtre d'erreur le dit ; ne lancez pas KernelPulse avec plus de droits que nécessaire.
- **L'écriture sur disque échoue** : les mesures restent en mémoire et le collecteur réessaie seul. Libérez de l'espace disque, vérifiez que le dossier d'historique est accessible en écriture, ou appuyez sur **Écrire maintenant** une fois le problème réglé.
- **L'analyse IA échoue** : vérifiez le fournisseur et la clé dans Réglages, « Analyse IA », votre connexion réseau, et que `claude` est installé si vous utilisez Claude Code.
- **Un événement récent manque dans les listes de l'Historique** : il attend peut-être encore en mémoire ; patientez jusqu'à la prochaine écriture ou appuyez sur **Écrire maintenant**.

## KernelPulse n'est pas un antivirus

KernelPulse n'est pas un antivirus. Il observe l'activité de votre ordinateur et vous aide à la comprendre, mais il ne détecte pas, ne bloque pas et ne supprime pas les logiciels malveillants. Gardez votre antivirus activé.

- Une **signature d'éditeur valide** (pastille « Vérifié ») ne garantit pas qu'un programme est sûr.
- Le rapport de l'IA **peut être faux** : ne désactivez jamais une protection sur sa seule foi.
- Face à un programme suspect, **analysez-le avec votre antivirus** plutôt que de vous fier à KernelPulse. Aucun écran de KernelPulse ne dit qu'un programme est « sûr » ou « malveillant ».
