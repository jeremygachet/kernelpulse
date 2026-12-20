[English](USER-GUIDE.md) | Français

# Guide d'utilisation de KernelPulse

KernelPulse montre ce que fait chaque programme de votre ordinateur, le nomme en langage clair et garde un historique local pour revenir sur ce qui s'est passé. Ce guide vous accompagne du premier lancement jusqu'aux réglages, et liste quoi essayer quand quelque chose ne marche pas.

> **KernelPulse n'est pas un antivirus.** Il observe l'activité de votre ordinateur et vous aide à la comprendre, mais il ne détecte pas, ne bloque pas et ne supprime pas les logiciels malveillants. Gardez votre antivirus activé.

## Démarrage rapide

KernelPulse se compose de deux programmes :

- **`kernelpulse-collector`** : un petit programme d'arrière-plan, sans fenêtre. Il mesure votre ordinateur toutes les quelques secondes, enregistre l'historique, détecte les problèmes et envoie les notifications du bureau. Il continue à travailler quand la fenêtre est fermée.
- **`kernelpulse`** : la fenêtre. Elle affiche la vue en direct et lit l'historique enregistré par le collecteur.

1. Installez les deux programmes (voir « Installer et désinstaller » plus bas), puis lancez le collecteur avec votre session, une fois pour toutes : exécutez `kernelpulse-collector --install-autostart` dans un terminal, ou lancez le script d'installation avec `-Autostart` (Windows) ou `--autostart` (Linux) : une installation simple ne fait que rafraîchir un démarrage automatique qui existe déjà. (`--autostart-status` dit s'il est installé, `--uninstall-autostart` le retire.) Sans collecteur, la fenêtre fonctionne mais rien n'est enregistré : un bandeau vous le dit, donne l'heure du dernier enregistrement et propose un bouton **Démarrer le collecteur**, qui le lance tout de suite. Le collecteur ainsi lancé continue quand vous fermez la fenêtre ; si vous avez ouvert KernelPulse depuis un terminal, fermer ce terminal peut l'arrêter.
2. Lancez `kernelpulse`. Au premier lancement, il affiche l'avis n'est pas un antivirus, puis propose une **visite guidée** d'environ deux minutes (« Faire la visite guidée (2 min) » / « Plus tard » / « Ne plus proposer »). Vous pouvez la rejouer à tout moment depuis le menu **Aide**.
3. Choisissez la langue (français ou anglais) et le mode (Simple ou Avancé) dans la barre du haut. Les deux se changent en un clic, quand vous voulez.

Appuyez sur `F1` à tout moment pour ouvrir l'aide. Les icônes `?` à côté des titres et des colonnes expliquent chaque partie de l'écran.

## Modes Simple et Avancé

- Le **mode Simple** sert à regarder votre ordinateur sans jargon. Une **ligne de temps** montre le processeur, la mémoire et le disque sur la période que vous choisissez (une heure au départ ; le panneau réseau reste vide pour l'instant, et les moments où vous étiez absent ne sont pas encore marqués) : cliquez pour choisir un instant, glissez pour choisir une période, double-cliquez pour revenir à toute la période. En dessous, une ligne par **application** avec une fiche : ce que c'est, son éditeur et son **impact** (Faible, Moyen, Élevé). Un fil d'**alertes** liste ce qui demande votre attention, ou dit que rien n'en demande.
- Le **mode Avancé** est la vue complète : jauges du processeur par cœur, mémoire, swap, GPU, charge, durée de fonctionnement, **tableau des processus** triable, panneau de détails, vue Historique, onglet Problèmes, onglet Diagnostic et réglages. Il a des raccourcis clavier (voir plus bas).

Un impact élevé n'est pas un problème en soi : un jeu ou un export vidéo est fait pour consommer beaucoup. Si l'ordinateur semble lent, regardez d'abord les applications au plus fort impact.

## La liste des applications (mode Simple)

Une ligne par application (tous les processus d'un programme ensemble, le plus lourd d'abord). Chaque ligne montre le nom et l'éditeur, la pastille de signature, l'impact et, pour le processeur, la mémoire et le disque, une petite **courbe des dernières minutes** avec la valeur actuelle (mise en évidence quand elle est élevée). Les courbes viennent de ce que la fenêtre garde en mémoire, un point par collecte, et ne lisent pas l'historique. La colonne **Réseau** est un **nombre de connexions** (connexions TCP établies et points d'écoute UDP ouverts), pas un débit : aucun système ne donne le trafic de chaque programme sans droits d'administrateur.

- **Tri** : cliquez sur un en-tête pour trier sur cette colonne, cliquez à nouveau pour inverser. L'ordre est mémorisé.
- **Sélection** : un clic n'importe où sur une ligne ouvre la fiche de l'application (voir plus bas).
- **Menu de ligne** : le bouton **...** d'une ligne, ou un clic droit, ouvre le même menu : **Tuer** (avec sa confirmation, voir « Fermer un processus sans risque »), **Priorité** (Plus haute, Normale, Plus basse), **Événements...**, **Détails...** et **Ouvrir l'emplacement du fichier**. Une entrée inutilisable est grisée et dit pourquoi.
- **Événements** ouvre une fenêtre avec ce qui a été enregistré sur le programme pendant les 7 derniers jours : démarrages, arrêts et alertes (200 lignes au plus, les plus récentes d'abord). C'est la seule partie de la liste qui lit la base d'historique, et elle ne la lit qu'une fois, à l'ouverture de la fenêtre.
- **Caméra, microphone et localisation** : une petite icône sur une ligne dit que l'application a été **vue** en train d'utiliser l'un d'eux pendant les dernières 24 heures (pleine sur une pastille teintée quand c'est en cours). C'est une piste, pas un verdict : le système ne montre pas tous les accès, certains peuvent donc manquer (voir « Ce qui est mesuré, et ses limites »). Quand l'ordinateur ne donne aucune source, aucune icône n'est affichée et la liste dit que l'usage n'est pas mesuré.
- **Fenêtre étroite** : la description part d'abord, puis les mots des pastilles et les courbes, puis la fin du nom ; en dernier, des colonnes entières sont retirées (Réseau, Disque, Signature, Processus, Mémoire, CPU, Impact, dans cet ordre). Ce qu'une colonne contenait reste dans l'info-bulle et dans le nom accessible de la ligne, et l'en-tête Application nomme la colonne triée quand elle a été retirée. Les boutons d'une ligne restent toujours.

**La fiche d'une application** (clic sur une ligne) commence par ses actions, puis donne le **CPU, la mémoire, le disque, le GPU et les connexions** du programme. Le débit réseau est « Non mesuré », avec la raison. Le bloc **À propos** dit ce qu'est le programme. Le bloc **Caméra, microphone et localisation** donne, pour chacun, « en cours d'utilisation », « dernière utilisation » avec la date, « démarré ... fin inconnue » ou « rien vu » ; « (information incomplète) » signifie que la source est limitée. Le bloc **Fichier** donne le nom, la version, la taille, les dates de création et de modification, le moment où KernelPulse a vu le fichier pour la première fois, l'éditeur et, quand le certificat de signature en indique un, son pays. **Ouvrir l'emplacement** ouvre le dossier du fichier et, sous Windows, **Propriétés du fichier** ouvre la fenêtre de propriétés du système pour le fichier ; les deux s'exécutent à l'écart de la fenêtre, et un message dit quand le système n'a pas pu le faire. Le fichier est lui aussi lu à l'écart : s'il ne peut pas être lu en 5 secondes, la fiche dit que le fichier ne peut pas être lu.

## Lire le tableau des processus

Mode Avancé, onglet Processus. Une ligne par processus : PID, utilisateur, priorité (nice), état, processeur, **GPU**, mémoire, threads, lectures et écritures disque, durée, nom et ligne de commande. Cliquez sur un en-tête pour trier (`F6` inverse l'ordre), tapez dans le champ de recherche (`F3` ou `Ctrl+F`) pour filtrer, appuyez sur `F5` pour l'arbre parent / enfant. Chaque en-tête de colonne a une icône `?` qui l'explique. Un clic n'importe où sur une ligne, nom compris, la sélectionne et affiche son **panneau de détails** ; un clic droit ouvre le menu d'actions.

- **GPU** : la part du processeur graphique que le programme utilise, pour son moteur le plus occupé (100 % signifie que ce moteur est pleinement utilisé). Un **tiret** signifie que l'ordinateur ne donne aucune mesure, ce qui n'est pas la même chose que 0 %. L'en-tête de la fenêtre montre aussi une jauge GPU, et le panneau de détails une courbe GPU sur les dernières minutes gardées en mémoire. Le GPU n'est pas enregistré dans l'historique : il n'est affiché qu'en direct.
- **Grouper par programme** met une ligne par programme : le processeur, la mémoire, le disque et le GPU de ses instances sont additionnés, et PID, utilisateur, priorité et état listent les valeurs distinctes des instances (cinq au plus, puis « ... » ; laissez le pointeur une seconde sur la cellule pour les voir toutes). La colonne commande reste vide.

Les pastilles disent ce que l'on sait de l'éditeur d'un programme :

- **Vérifié** : le programme porte une signature d'éditeur valide. Cela ne garantit pas que le programme est sûr.
- **Packagé** : un gestionnaire de paquets de votre système possède le fichier.
- **Non signé** : aucune signature valide et aucun paquet ne le possède.
- **Inconnu** : KernelPulse n'a aucune information.

Les noms, chemins et lignes de commande viennent des programmes eux-mêmes. KernelPulse les affiche comme du texte brut, jamais comme des instructions, et masque les secrets (mots de passe, jetons) des lignes de commande avant de les enregistrer ou de les envoyer où que ce soit.

## La période affichée

La ligne de temps du mode Simple, les courbes de l'onglet Processus et celles de l'onglet Historique partagent une même liste de **périodes** : **5 min, 1 h, 3 h, 1 jour, 3 jours, 14 jours, 30 jours**. Le choix est unique pour toute la fenêtre et mémorisé ; tant que vous n'avez rien choisi, le mode Simple montre 1 heure et l'onglet Processus 5 minutes.

- Une période plus longue que l'historique conservé (voir Rétention dans les réglages) est **grisée**, avec la raison dans son info-bulle et un lien vers les réglages.
- La **bande d'aperçu** à côté de la liste montre plus d'historique : faites glisser son cadre pour déplacer la fenêtre affichée, ou un bord du cadre pour la redimensionner. Au clavier : gauche et droite déplacent la fenêtre, `Page précédente` et `Page suivante` la déplacent de sa propre longueur, haut et bas la redimensionnent, `Début` va au début de l'historique affiché et `Fin` revient à maintenant. **Revenir à maintenant** fait de même à la souris.
- Les heures et les dates sont affichées dans votre **fuseau horaire**, tel qu'il était à chaque instant : un changement d'heure d'été ne décale pas les étiquettes.
- La partie la plus ancienne d'une longue fenêtre vient de l'historique sous forme de **moyennes par minute ou par heure** : un pic bref peut y être aplati, et une note le dit. Pendant la lecture de l'historique, « Lecture de l'historique... » s'affiche, et une ligne dit quand il ne peut pas être lu.
- Les programmes sont conservés moins longtemps que le système dans son ensemble. Avec le préréglage **Léger**, les courbes des programmes et la courbe du disque ne remontent qu'à 14 jours : une ligne le dit quand la fenêtre va plus loin.

## Fermer un processus sans risque

Clic droit sur une ligne pour le menu d'actions, ou `Suppr` (terminer, demande polie) et `F9` (tuer, immédiat) dans l'onglet Processus. En mode Simple, chaque ligne d'application a un bouton Tuer, aussi dans son menu, et la fiche a un bouton Fermer.

- **Chaque action demande une confirmation** et dit ce qui va se passer. **Terminer** demande au programme de se fermer lui-même et lui laisse le temps d'enregistrer son travail ; **Tuer** l'arrête tout de suite et le travail non enregistré est perdu. Essayez d'abord Terminer.
- Les **programmes protégés** (programmes système essentiels) demandent de **taper leur nom** pour confirmer, afin qu'un clic malheureux ne puisse pas les arrêter.
- Avant d'agir, KernelPulse vérifie à nouveau que le numéro appartient toujours au même programme : un numéro réutilisé par un autre programme n'est jamais touché par erreur.
- Vous pouvez agir sur tout un arbre de processus ou sur toutes les instances d'un programme. Fermer un programme peut fermer ce qui en dépend : lisez la fenêtre de confirmation.
- La confirmation s'ouvre sur **Annuler**, et une touche maintenue (par exemple `Entrée`) ne confirme jamais : vous devez choisir Confirmer vous-même.

## Historique, rétention et écriture sur disque

Le collecteur enregistre l'historique dans une base locale (SQLite), dans votre dossier de données utilisateur. Rien n'est envoyé nulle part. En mode Avancé, la vue **Historique** montre les courbes sur la période affichée (voir plus haut), les plus gros consommateurs, le journal des démarrages et arrêts et les problèmes passés.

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

**Ignorer à l'avenir** arrête les alertes pour un programme que vous connaissez et en qui vous avez confiance. La règle est liée à l'**emplacement du programme et à son éditeur** (ou à son empreinte), pas au nom seul : un autre programme qui porte simplement le même nom est toujours signalé. Les règles d'exception sont conservées dans les réglages. Quand une même alerte regroupe plusieurs programmes (des nouvelles applications d'un même dossier, par exemple), seul le programme que vous ignorez quitte le groupe ; les autres restent signalés. L'alerte disparaît aussitôt, et un programme ignoré le reste.

**Plage habituelle et tri.** KernelPulse apprend, sur cet ordinateur seulement, ce qui est habituel pour chaque programme (médiane et 95e centile de son processeur et de sa mémoire, à 3 % près) dès qu'il a au moins 240 minutes d'historique ; l'historique ne garde que les plus gros consommateurs de chaque période (les 30 du processeur et les 30 de la mémoire par défaut), ces minutes sont donc celles où le programme en faisait partie, et la ligne « Habituel : » décrit le programme quand il est parmi les plus gourmands ; il repère aussi une mémoire qui grossit lentement à partir de 3 jours d'historique. Une alerte de croissance de mémoire ou d'usage soutenu du processeur qui reste **dans la plage habituelle de son programme** est abaissée d'Avertissement à **Information** et dit pourquoi (« dans la plage habituelle du programme ») ; elle n'est pas cachée : cochez **Afficher les infos** pour la voir. Les alertes critiques, les usurpations, les nouvelles applications et les autres types ne sont jamais abaissés. Deux commutateurs de la carte **Alertes** de l'onglet Réglages le commandent : **Apprendre ce qui est habituel pour chaque programme** active ou coupe tout ce calcul local (en mode Simple comme en mode Avancé) et, en mode Avancé, **Abaisser les alertes qui restent dans la plage habituelle** ne coupe que l'abaissement (grisé tant que le premier est coupé). Ils s'appliquent aussitôt, les alertes déjà affichées restent visibles et rien ne quitte votre PC. Il est calculé sur votre propre historique, sans réseau et sans IA. Le collecteur n'a pas de plage habituelle pendant la première minute après son démarrage : les alertes levées alors ne sont pas abaissées. Une alerte abaissée n'est jamais cachée sans raison : le mode Simple les compte au-dessus de ses cartes et écrit « dans la plage habituelle du programme » sur chacune, comme l'onglet Problèmes, et l'Historique les marque de la même façon.

**Par incident** regroupe en une ligne les alertes du même programme (ou du même programme parent) espacées de moins de 10 minutes ; il lit les 5 000 alertes les plus récentes de la période.

Les notifications du bureau se règlent ou se désactivent dans les réglages. Elles sont envoyées par le collecteur, ne contiennent jamais de ligne de commande et sont limitées à une par programme toutes les 15 minutes.

## Analyse IA

KernelPulse peut demander à une IA d'expliquer un processus. C'est facultatif et jamais automatique.

- **Fournisseurs** : l'API Claude, l'API Gemini (chacune demande une clé d'API) ou Claude Code (utilise l'outil en ligne de commande `claude` installé sur votre ordinateur). Choisissez-en un dans Réglages, « Analyse IA ».
- **Clés** : la clé d'API est conservée dans le trousseau de clés de votre système. Elle n'est jamais écrite dans un fichier, dans l'historique ni dans un journal. Les variables d'environnement `ANTHROPIC_API_KEY` et `GEMINI_API_KEY` ne servent que si aucune clé n'est enregistrée.
- **Un clic, puis une conversation** : choisissez un processus (clic droit, « Analyser avec l'IA », ou le bouton **Expliquer avec l'IA** de sa fiche) et cliquez sur **Analyser**. La réponse est une **fiche** courte : en bref, ce qu'est le programme, sa consommation, les points d'attention, que faire, et des pistes pour aller plus loin. Vous pouvez ensuite poser d'autres questions dans une conversation, en tapant ou en cliquant sur l'une des questions suggérées, ce qui ne fait que remplir le champ. **10 questions** au plus par analyse : chacune renvoie le dossier et toute la conversation, le coût augmente donc, et l'écran affiche une estimation des jetons (marquée « ≈ »).
- **Nouvelle analyse** relit les mesures actuelles et vide la conversation. Une demande en cours est **abandonnée** : sa réponse n'est pas affichée. Claude Code est arrêté aussitôt. Une demande à l'API Claude ou à l'API Gemini ne peut pas être interrompue : la prochaine analyse attend alors sa fin, 10 minutes au plus pour Claude, 2 minutes pour Gemini, et l'écran le dit.
- **Vie privée** : rien n'est envoyé avant que vous cliquiez sur **Analyser**, puis sur **Envoyer** pour chaque question. Avant cela, un **dossier** est préparé et vous pouvez le lire sous « Voir ce qui sera envoyé » : il est mis en forme pour la lecture, et **Texte exact** montre tout, tel que c'est envoyé. Les secrets des lignes de commande et les noms d'utilisateur sont masqués. Les noms et chemins de processus sont traités comme du texte non fiable, pas comme des instructions. Le dossier est construit depuis la base d'historique : il peut avoir jusqu'à un délai d'écriture de retard.
- **Plus d'analyses** : **Expliquer cette alerte** sur n'importe quelle alerte (aussi quand le processus est terminé : le dossier est construit d'après l'historique, lignes de commande masquées) ; **Faire le point** dans Problèmes pour la période affichée ; et le dossier d'un programme couvre toutes ses instances, son éditeur, sa plage habituelle et sa tendance. Les dates sont à votre heure locale, avec le décalage.
- **Effort et modèle** : chaque type d'analyse a son effort par défaut (fiche medium, alerte low, point high), jamais au-dessus de votre réglage ; Réglages, Analyse IA, avancé, permet de donner un modèle par type (vide = modèle du fournisseur). Les deux sont montrés avant l'envoi.
- **Envoyer plus tard** (une ligne à part sous **Analyser**, qui ouvre ses choix sur place) : au lieu d'envoyer tout de suite, gardez le dossier tel que vous l'avez vu et envoyez-le **maintenant**, **quand le PC est inactif** ou **à telle heure**, éventuellement sur secteur seulement. Le fournisseur et le modèle sont fixés à la planification. Il ne part que tant que KernelPulse est ouvert, jamais en silence : une analyse manquée demande « L'envoyer maintenant ? ». Si le fournisseur change avant l'envoi, on vous redemande. Les analyses différées sont listées sur cette page, pas dans l'onglet Diagnostic, et c'est l'interface qui les garde.
- **Limites** : l'IA peut se tromper. Prenez sa réponse pour un avis à vérifier. Ne désactivez jamais une protection sur la seule foi de cette analyse ; aucun bouton n'est généré à partir d'un rapport.

## Réglages

L'onglet Réglages est une liste de cartes : **Apparence** (thème, langue, taille du texte), **Collecte** (à quelle fréquence KernelPulse regarde votre ordinateur), **Historique** (rétention et écriture sur disque), **Alertes**, **Notifications de bureau** et **Analyse IA**. Un clic sur un nom de la liste amène sa carte à l'écran.

- **Il n'y a pas de bouton Enregistrer.** Chaque changement s'applique tout de suite et est enregistré en arrière-plan : les curseurs au relâchement, les champs de texte à la validation. Si le fichier de réglages ne peut pas être écrit, « Vos modifications ne sont pas encore enregistrées. » reste affiché avec un bouton **Réessayer**.
- **Parties simple et avancée.** Chaque carte commence par quelques choix simples : par exemple la **Réactivité** (Économe, Équilibré, Réactif : à quelle fréquence la fenêtre se rafraîchit, à quelle fréquence une mesure est enregistrée et la durée des graphiques en direct) et la **Sensibilité** des alertes (Faible, Normale, Élevée : les seuils et les durées des règles de problèmes). **Réglages avancés** montre les valeurs une à une ; ils sont ouverts par défaut en mode Avancé et repliés en mode Simple. Des valeurs qui ne correspondent à aucun niveau s'affichent comme **Personnalisé**.
- **Conserver moins d'historique demande d'abord confirmation.** Raccourcir une durée de rétention ou baisser le plafond de taille ouvre une confirmation, car les données plus anciennes sont supprimées au prochain nettoyage. **Annuler** défait tout le changement.
- **Échap** dans un champ redonne la valeur précédente. Parcourir la page avec `Tab` ne change rien.
- **Rétablir les valeurs par défaut** rétablit la carte où vous êtes et rien d'autre ; la langue et une pause des notifications restent.

## L'onglet Diagnostic

Mode Avancé, onglet Diagnostic : de quoi cet ordinateur est fait, et ce que KernelPulse peut y mesurer. Blocs : **Matériel** (ordinateur, système, processeur, mémoire, disques, cartes réseau, graphique), **Activité** (processeur total et par cœur, mémoire et swap, disques, réseau), **Capacités** (chaque mesure est Disponible, Limitée ou Indisponible, avec la raison), **Collecteur**, **Base d'historique**, **Notifications** (ce qu'a fait la politique de notification, écrit par le collecteur une fois par heure) et **Fournisseur d'IA** (configuré, et joignable après un clic sur Vérifier). Une mesure sans source affiche « non mesuré » et pourquoi, jamais 0. **Copier le rapport de diagnostic** copie le texte de l'onglet ; il ne contient rien que l'onglet ne montre pas.

- L'onglet lit l'ordinateur à son ouverture et au clic sur **Relire**, à l'écart de la fenêtre. La date en haut dit quand le matériel, les capacités, la base et les notifications ont été lus. L'activité et le collecteur sont en direct, sauf quand l'affichage est en pause (« figé »).
- Une lecture qui dure plus de 20 secondes est abandonnée. Après deux lectures abandonnées, redémarrez KernelPulse pour relire.
- L'usage normal n'exige aucun droit d'administrateur. Une ligne qui dépend des droits le dit ; quand le collecteur tourne, elle dit que le collecteur mesure avec ses propres droits. Windows ne donne les températures qu'aux administrateurs.
- **Tâches de fond** : la section liste les tâches lourdes que le collecteur exécute par étapes courtes (la mise à jour horaire des plages habituelles) avec leur état (Planifiée, En attente et pourquoi, En cours, Suspendue, Terminée, Échouée, Annulée). Vous pouvez en suspendre, reprendre ou annuler une, pas la différer. Une tâche échouée le dit par une phrase simple ; le détail technique est dans son info-bulle. Les analyses différées par « Envoyer plus tard » ne sont pas listées ici : elles sont sur la page IA. Elles demandent le collecteur ; sans lui, la section le dit.
- Dans une fenêtre étroite, les onglets passent sur une seconde ligne.

## Ce qui est mesuré, et ses limites

Ce pour quoi un ordinateur ne donne aucune valeur est affiché « non mesuré » (un tiret, ou une phrase), jamais 0. L'onglet Diagnostic dit quelle source est utilisée ou pourquoi il n'y en a pas.

- **GPU** (colonne, jauge, courbe, tuile de la fiche). *Windows* : les compteurs de performance « GPU Engine » ; pour un programme, son type de moteur le plus occupé, les instances d'un type additionnées, 100 % au plus ; pour tout l'ordinateur, le moteur physique le plus occupé. Le rendu logiciel (Microsoft Basic Render Driver) et les processeurs neuronaux (NPU) ne sont pas comptés comme un GPU. *Linux* : les temps de moteur que les pilotes graphiques publient pour chacun de leurs clients (DRM, `/proc/<pid>/fdinfo`) ; sans droits d'administrateur, seuls **vos propres programmes** sont vus, et l'onglet Diagnostic le dit ; un pilote qui ne donne qu'une seule valeur pour la carte donne le total et rien par programme. Le GPU est lu avec la collecte, espacé quand le lire coûte cher, et **n'est pas enregistré dans l'historique** : il n'est qu'en direct.
- **Connexions par application** (colonne Réseau de la liste simple, tuile Connexions) : le nombre de connexions TCP établies et de points d'écoute UDP ouverts du programme, lu toutes les 5 secondes au plus. Aucune adresse distante ni aucun nom d'hôte n'est conservé. C'est un nombre, **pas un débit** : le débit réseau par programme ne peut pas être mesuré sans droits d'administrateur. *Linux* : sans droits d'administrateur, les programmes des autres utilisateurs ne peuvent pas être lus.
- **Caméra, microphone et localisation par application.** *Windows* : lus dans les enregistrements des paramètres de confidentialité (« activité récente »), ceux de votre compte et ceux de tout l'ordinateur (surtout des services, qui apparaissent sous leur programme hôte, par exemple `svchost.exe`, car les enregistrements de l'ordinateur sont rapprochés par chemin), en lecture seule et sans droits d'administrateur, toutes les 10 secondes au plus. Quelques applications Windows intégrées ou du Store ne peuvent pas être associées à un programme, elles peuvent donc manquer : l'onglet Diagnostic garde ces mesures à **Limitée**, en permanence. Un enregistrement appartient à une application (un programme, ou un paquet), pas forcément à un seul processus. *Linux* : un accès est vu tant qu'il dure, par les fichiers ouverts des programmes, et sa fin est retenue 24 heures (pas après un redémarrage). La caméra est vue par les périphériques vidéo ouverts, qui ne sont pas toujours des caméras ; le microphone par les périphériques audio, et derrière un serveur de son (PipeWire, PulseAudio) c'est le serveur qui est montré à la place du programme ; la localisation **n'est pas mesurée**. Les programmes des autres utilisateurs exigent des droits d'administrateur.
- Une icône ou un état est **une piste, pas un verdict** : « rien vu » ne veut pas dire que rien ne s'est passé.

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

## Installer et désinstaller

Il n'y a pas encore de paquet d'installation. Deux scripts par système installent les deux programmes **pour votre utilisateur, sans droits d'administrateur**, et les retirent proprement (les commandes et les détails sont dans le [guide de compilation](BUILD.fr.md#installer-et-désinstaller)) : `scripts\windows\install.ps1` et `uninstall.ps1`, `scripts/linux/install.sh` et `uninstall.sh`. Sous Windows, KernelPulse apparaît aussi dans **Paramètres > Applications > Applications installées**.

- **Installer** à nouveau met à jour : les programmes en cours d'exécution depuis ce dossier sont arrêtés, remplacés (la version précédente est remise si une étape échoue) et le collecteur est relancé s'il tournait. Une mise à jour n'active ni ne désactive jamais le démarrage automatique ; `--autostart` / `-Autostart` l'active.
- **Désinstaller** arrête les programmes lancés depuis le dossier d'installation, retire le démarrage automatique, les fichiers, le raccourci et l'entrée. **L'historique, les réglages et les clés d'API sont conservés** sauf si vous demandez de les supprimer (le script le demande ; `--purge-data` / `-PurgeData` le fait sans demander). Les supprimer est définitif.
- À la main : `kernelpulse-collector --uninstall` retire le démarrage automatique ; avec `--purge-data`, il supprime aussi l'historique, les réglages et, par `kernelpulse --delete-api-keys`, les clés du trousseau. Faites-le **avant** de supprimer les programmes.

## Ligne de commande

Les deux programmes répondent à `--help` (`-h`) et `--version` (`-V`) ; l'aide est écrite dans la langue de votre système.

| Programme | Option | Effet |
|---|---|---|
| `kernelpulse` | `--delete-api-keys` | Supprimer les clés d'API conservées dans le trousseau du système et quitter. |
| `kernelpulse` | `--help`, `--version` | Afficher l'aide ou la version, puis quitter. |
| `kernelpulse-collector` | `--foreground` | Rester attaché au terminal (Linux : journal sur stderr). |
| `kernelpulse-collector` | `--once` | Prendre un échantillon, l'écrire dans l'historique et quitter. |
| `kernelpulse-collector` | `--install-autostart` | Démarrer avec votre session (refusé depuis un dossier temporaire ou de téléchargements). |
| `kernelpulse-collector` | `--uninstall-autostart` | Supprimer le démarrage automatique. |
| `kernelpulse-collector` | `--autostart-status` | Dire si le démarrage automatique est installé et si le binaire est inchangé. |
| `kernelpulse-collector` | `--refresh-autostart` | Après une mise à jour : enregistrer la nouvelle empreinte du programme s'il est celui qui est inscrit ; un démarrage automatique que vous avez désactivé le reste. |
| `kernelpulse-collector` | `--uninstall` | Supprimer le démarrage automatique avant que les programmes ne soient supprimés. L'historique, les réglages et les clés d'API sont conservés. |
| `kernelpulse-collector` | `--purge-data` | Avec `--uninstall` : supprimer aussi l'historique, les réglages et les clés d'API. C'est définitif. |
| `kernelpulse-collector` | `--help`, `--version` | Afficher l'aide ou la version, puis quitter. |

Une option inconnue affiche l'aide et se termine par une erreur.

## FAQ

**Mes données sont-elles envoyées quelque part ?** Non. L'historique reste dans une base locale que seul votre utilisateur peut lire. La seule chose qui puisse quitter votre ordinateur est un dossier IA que vous lisez et envoyez vous-même.

**Ralentit-il mon ordinateur ?** Il est conçu pour être léger : le collecteur échantillonne lentement et regroupe ses écritures. Les chiffres mesurés et l'état des budgets sont dans le README.

**Un programme « Vérifié » est-il sûr ?** Pas forcément. La pastille dit seulement que la signature de l'éditeur est valide.

**Pourquoi l'historique est-il vide ?** Le collecteur ne tourne probablement pas. La fenêtre le dit, montre l'heure du dernier enregistrement et propose un bouton **Démarrer le collecteur** ; `kernelpulse-collector --install-autostart` le lance à chaque session.

**Pourquoi un tiret à la place d'un nombre, ou pas d'icône ?** L'ordinateur ne donne aucune valeur pour cela (« non mesuré »), ce qui n'est pas la même chose que 0. Voir « Ce qui est mesuré, et ses limites » et l'onglet Diagnostic.

**Pourquoi la liste des périodes grise-t-elle certains choix ?** L'historique conservé ne remonte pas aussi loin. Augmentez la rétention dans les réglages : cela vaut pour ce qui est enregistré à partir de là.

**Puis-je perdre de l'historique ?** Après un arrêt brutal, jusqu'à un délai d'écriture (5 minutes par défaut). Vous pouvez réduire ce délai dans les réglages, au prix de plus d'écritures sur disque.

**Où sont mes données ?** Dans le dossier de données utilisateur de votre système (la base d'historique et le journal du collecteur) et le dossier de configuration (les réglages). Les supprimer remet KernelPulse à zéro.

## Dépannage

- **Bandeau disant que le collecteur est absent** : cliquez sur **Démarrer le collecteur** dans le bandeau. S'il dit que le collecteur est introuvable dans le dossier de KernelPulse, réinstallez KernelPulse pour que les deux programmes soient dans le même dossier ; s'il s'est arrêté aussitôt ou ne répond pas, réessayez, et lisez `collector.log` dans le dossier de données, qui dit pourquoi. Pour qu'il démarre à chaque session, exécutez `kernelpulse-collector --install-autostart` (le bandeau ne le conseille que si le démarrage automatique n'est pas installé).
- **Le collecteur s'est arrêté tout seul** : quand il s'arrête, `collector.log` donne la raison (Ctrl+C, le terminal a été fermé, la session se termine, un arrêt a été demandé, ou une erreur). Quand l'exécution précédente ne s'est pas arrêtée proprement (tué, plantage, coupure de courant), le démarrage suivant l'écrit, avec l'heure du dernier enregistrement de l'historique, et une panique est écrite avec son message et son emplacement. Un collecteur lancé depuis un terminal peut s'arrêter quand ce terminal est fermé.
- **Bandeau « Le collecteur en cours d'exécution est d'une autre version de KernelPulse : mode local, courbes d'historique issues de la base seule. » (versions différentes)** : la fenêtre et le collecteur doivent être de la même version. Redémarrez le collecteur : fermez votre session et rouvrez-la, ou arrêtez `kernelpulse-collector` et relancez-le. En attendant, la fenêtre fonctionne seule et les courbes viennent de la base uniquement.
- **Bandeau disant que le collecteur est refusé comme programme inattendu** : un autre programme répond là où le collecteur devrait. Fermez-le, ou réinstallez KernelPulse depuis sa page officielle, puis relancez KernelPulse.
- **Un processus ne se ferme pas** : vous n'avez peut-être pas les droits (programme d'un autre utilisateur ou du système). La confirmation ou la fenêtre d'erreur le dit ; ne lancez pas KernelPulse avec plus de droits que nécessaire.
- **« Vos modifications ne sont pas encore enregistrées. »** : le fichier de réglages ne peut pas être écrit. Libérez de l'espace disque ou vérifiez ses droits d'accès, puis cliquez sur **Réessayer**.
- **L'écriture sur disque échoue** : les mesures restent en mémoire et le collecteur réessaie seul. Libérez de l'espace disque, vérifiez que le dossier d'historique est accessible en écriture, ou appuyez sur **Écrire maintenant** une fois le problème réglé.
- **L'analyse IA échoue** : vérifiez le fournisseur et la clé dans Réglages, « Analyse IA », votre connexion réseau, et que `claude` est installé si vous utilisez Claude Code.
- **Un événement récent manque dans les listes de l'Historique** : il attend peut-être encore en mémoire ; patientez jusqu'à la prochaine écriture ou appuyez sur **Écrire maintenant**.

## KernelPulse n'est pas un antivirus

KernelPulse n'est pas un antivirus. Il observe l'activité de votre ordinateur et vous aide à la comprendre, mais il ne détecte pas, ne bloque pas et ne supprime pas les logiciels malveillants. Gardez votre antivirus activé.

- Une **signature d'éditeur valide** (pastille « Vérifié ») ne garantit pas qu'un programme est sûr.
- Le rapport de l'IA **peut être faux** : ne désactivez jamais une protection sur sa seule foi.
- Face à un programme suspect, **analysez-le avec votre antivirus** plutôt que de vous fier à KernelPulse. Aucun écran de KernelPulse ne dit qu'un programme est « sûr » ou « malveillant ».
