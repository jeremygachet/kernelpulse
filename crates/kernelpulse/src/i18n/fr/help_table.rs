//! French catalog, domain `help_table`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "help_table.anomaly.crash_loop.body",
        "Signalé quand un même programme se termine vite et redémarre {crash_count} fois en {crash_secs} s. Ce sont les valeurs par défaut ; elles se modifient dans les réglages.\n\nLa gravité dépend de qui lance le programme. Quand un interpréteur de commandes ou un outil de compilation le relance sans cesse (un script, une compilation), c'est une commande répétée plutôt qu'un programme qui échoue : il est listé en Info et jamais notifié, sauf s'il se trouve dans un dossier temporaire ou de téléchargements, où il reste en Attention. Quand un gestionnaire de services le relance, ou quand le parent est inconnu ou une application ordinaire (un navigateur qui lance ses auxiliaires), c'est une Attention. Une liste intégrée d'outils éphémères du système, reconnus à leur seul chemin système, n'est jamais signalée.\n\nQue faire : le programme échoue dès son démarrage, ou quelque chose le relance sans cesse. Cherchez une mise à jour, consultez ses propres journaux, et arrêtez ce qui le relance si ce n'est pas utile.",
    ),
    (
        "help_table.anomaly.crash_loop.title",
        "Boucle de plantage / redémarrage",
    ),
    (
        "help_table.anomaly.fork_bomb.body",
        "Signalé quand un processus a plus de {children} processus enfants directs. C'est la valeur par défaut ; elle se modifie dans les réglages.\n\nQue faire : certains programmes lancent légitimement beaucoup d'auxiliaires (une compilation, un navigateur). Si ce n'est pas attendu, fermez le programme parent normalement ; l'arrêter arrête aussi ses enfants.",
    ),
    (
        "help_table.anomaly.fork_bomb.title",
        "Explosion de processus enfants",
    ),
    (
        "help_table.anomaly.impersonation.body",
        "Signalé quand un programme porte le nom d'un programme système bien connu mais ne s'exécute pas depuis son emplacement habituel, ou n'est pas signé par son éditeur habituel. Il est toujours critique. Il n'y a pas de seuil chiffré : la règle examine le chemin et l'éditeur.\n\nQue faire : c'est un indice, pas un verdict. KernelPulse n'est pas un antivirus : analysez le programme avec votre antivirus, et n'arrêtez pas un programme système sur cette seule alerte.",
    ),
    (
        "help_table.anomaly.impersonation.title",
        "Usurpation probable",
    ),
    (
        "help_table.anomaly.io_storm.body",
        "Signalé quand un processus lit ou écrit plus de {io_mib} Mio par seconde pendant au moins {io_secs} s. Ce sont les valeurs par défaut ; elles se modifient dans les réglages.\n\nQue faire : c'est souvent une copie, une sauvegarde, une mise à jour ou une indexation. Attendez la fin ; si ce n'est pas prévu, cherchez quel programme l'a lancée.",
    ),
    ("help_table.anomaly.io_storm.title", "Tempête d'E/S disque"),
    (
        "help_table.anomaly.memory_hog.body",
        "Signalé quand un processus occupe plus de {mem_warn} % de la mémoire de l'ordinateur (avertissement) ou plus de {mem_crit} % (critique). Ce sont les valeurs par défaut ; elles se modifient dans les réglages.\n\nQue faire : enregistrez votre travail dans ce programme, puis fermez-le normalement. Si l'ordinateur est lent, le fermer libère la mémoire.",
    ),
    ("help_table.anomaly.memory_hog.title", "Mémoire excessive"),
    (
        "help_table.anomaly.memory_leak.body",
        "Signalé quand la mémoire d'un processus ne cesse de croître de plus de {leak_mib} Mio par minute sur une fenêtre de {leak_mins} minutes. Ce sont les valeurs par défaut ; elles se modifient dans les réglages.\n\nQue faire : relancer le programme rend la mémoire. Si le phénomène revient après chaque relance, cherchez une mise à jour du programme et signalez-le à son éditeur.",
    ),
    (
        "help_table.anomaly.memory_leak.title",
        "Fuite de mémoire probable",
    ),
    (
        "help_table.anomaly.new_application.body",
        "Signalé la première fois qu'un exécutable est vu sur cet ordinateur. C'est une information, qui devient un avertissement si le programme n'a pas de signature valide et n'appartient à aucun gestionnaire de paquets. Il n'y a pas de seuil chiffré.\n\nQue faire : si vous venez de l'installer, vous pouvez ignorer l'alerte. Si vous ne le reconnaissez pas, analysez-le avec votre antivirus. C'est un indice, pas un verdict.",
    ),
    (
        "help_table.anomaly.new_application.title",
        "Nouvelle application",
    ),
    (
        "help_table.anomaly.stuck_io.body",
        "Signalé quand un processus reste en attente disque non interruptible (état D) pendant au moins {stuck_secs} s. C'est la valeur par défaut ; elle se modifie dans les réglages.\n\nQue faire : regardez ce que le programme attend : un disque, une clé USB ou un partage réseau qui ne répond plus. Il ne peut pas être arrêté tant que l'attente dure ; réparer ou reconnecter le périphérique le libère en général.",
    ),
    ("help_table.anomaly.stuck_io.title", "Bloqué en E/S"),
    (
        "help_table.anomaly.sustained_cpu.body",
        "Signalé quand un processus utilise plus de {cpu_pct} % d'un cœur pendant au moins {cpu_secs} s. Ce sont les valeurs par défaut ; elles se modifient dans les réglages.\n\nQue faire : un programme très actif est souvent simplement au travail. Vérifiez dans le panneau de détail s'il s'agit d'une tâche que vous avez lancée. S'il reste actif sans raison, fermez-le d'abord normalement, et ne l'arrêtez de force que s'il ne répond pas.",
    ),
    ("help_table.anomaly.sustained_cpu.title", "CPU soutenu"),
    (
        "help_table.anomaly.zombie.body",
        "Signalé quand un processus est terminé mais que son parent ne l'a pas récupéré depuis au moins {stuck_secs} s. Il ne consomme presque rien. C'est la valeur par défaut ; elle se modifie dans les réglages.\n\nQue faire : en général rien. Il disparaît quand son parent réagit, ou quand le programme parent est fermé.",
    ),
    ("help_table.anomaly.zombie.title", "Zombie"),
    (
        "help_table.column.command.body",
        "La ligne de commande qui a lancé le processus : le programme et ses arguments. Cette colonne ne peut pas être triée.\n\nLes secrets repérés dans une ligne de commande sont masqués avant tout enregistrement ou envoi à une IA. KernelPulse l'affiche comme du texte et ne l'exécute jamais.",
    ),
    ("help_table.column.command.title", "Colonne Commande"),
    (
        "help_table.column.cpu.body",
        "La part d'un cœur du processeur que le processus utilise à l'instant. 100 % correspond à un cœur entier : un programme très actif peut donc dépasser 100 % sur un ordinateur à plusieurs cœurs.\n\nUne valeur élevée un court instant est normale ; un problème n'est signalé que si cela dure.",
    ),
    ("help_table.column.cpu.title", "Colonne CPU"),
    (
        "help_table.column.gpu.body",
        "La part du processeur graphique (GPU) que le processus utilise à l'instant, pour son moteur le plus occupé. 100 % signifie que ce moteur est pleinement utilisé.\n\nUn tiret signifie que l'ordinateur ne fournit aucune mesure du GPU, ce qui n'est pas la même chose que 0 %. Pour un programme à plusieurs instances, la valeur est leur somme. L'historique ne conserve pas cette valeur : elle est affichée en direct, et pour les dernières minutes gardées en mémoire.",
    ),
    ("help_table.column.gpu.title", "Colonne GPU"),
    (
        "help_table.column.mem.body",
        "La mémoire (RAM) que le processus occupe à l'instant : sa taille résidente.\n\nElle diffère de la taille virtuelle du panneau de détail, qui compte de l'espace d'adressage qui ne sera peut-être jamais utilisé.",
    ),
    ("help_table.column.mem.title", "Colonne Mémoire"),
    (
        "help_table.column.name.body",
        "Le nom du programme. Un même nom peut être porté par des programmes sans rapport, et n'importe qui peut le choisir : il ne prouve pas d'où vient le programme.\n\nLe panneau de détail indique le chemin complet du fichier.",
    ),
    ("help_table.column.name.title", "Colonne Nom"),
    (
        "help_table.column.nice.body",
        "La priorité d'ordonnancement du processus, de -20 (servi en premier) à 19 (servi en dernier). 0 est la valeur normale.\n\nUn programme à nombre élevé cède la place aux autres quand le processeur est occupé. Cliquez sur l'en-tête pour trier par priorité.",
    ),
    ("help_table.column.nice.title", "Colonne Priorité (nice)"),
    (
        "help_table.column.pid.body",
        "L'identifiant du processus : un numéro que le système donne à chaque programme en cours. Il est réutilisé quand le programme se termine.\n\nC'est le numéro à citer à un autre outil pour désigner précisément ce processus.",
    ),
    ("help_table.column.pid.title", "Colonne PID"),
    (
        "help_table.column.read.body",
        "La quantité de données que le processus lit sur les disques, par seconde.\n\nUn programme qui démarre, analyse des fichiers ou ouvre un gros document lit beaucoup un instant : c'est normal.",
    ),
    ("help_table.column.read.title", "Colonne Lecture disque"),
    (
        "help_table.column.state.body",
        "Une lettre indique ce que fait le processus : R en cours d'exécution, S en sommeil (il attend quelque chose, cas normal), D en attente du disque, T arrêté, Z zombie (terminé, pas encore récupéré par son parent), I inactif.\n\nLa plupart des processus dorment la plupart du temps : c'est normal.",
    ),
    ("help_table.column.state.title", "Colonne État"),
    (
        "help_table.column.threads.body",
        "Le nombre de threads du processus : les fils de travail indépendants qu'il exécute en même temps. Beaucoup de programmes en utilisent plusieurs ; un nombre très élevé mérite un coup d'œil.",
    ),
    ("help_table.column.threads.title", "Colonne Threads"),
    (
        "help_table.column.time.body",
        "Depuis combien de temps le processus tourne, depuis son démarrage.\n\nUn programme actif depuis des jours n'est pas un problème en soi ; un programme qui redémarre sans cesse affiche une durée courte.",
    ),
    ("help_table.column.time.title", "Colonne Durée"),
    (
        "help_table.column.user.body",
        "Le compte qui a lancé le processus. Les programmes du système tournent en général sous un compte système, les vôtres sous le vôtre.\n\nUn point d'interrogation signifie que le système ne l'a pas indiqué (droits insuffisants, ou processus terminé).",
    ),
    ("help_table.column.user.title", "Colonne Utilisateur"),
    (
        "help_table.column.write.body",
        "La quantité de données que le processus écrit sur les disques, par seconde.\n\nEnregistrer, télécharger ou installer écrit beaucoup un instant. Un programme qui écrit massivement longtemps est signalé comme tempête d'E/S disque.",
    ),
    ("help_table.column.write.title", "Colonne Écriture disque"),
    (
        "help_table.detail.disk.body",
        "La quantité de données que le processus lit et écrit sur les disques, par seconde, à l'instant. Les graphiques en dessous montrent les dernières minutes.",
    ),
    ("help_table.detail.disk.title", "Lecture et écriture disque"),
    (
        "help_table.detail.duration.body",
        "Depuis combien de temps le processus tourne, depuis son démarrage.",
    ),
    ("help_table.detail.duration.title", "Durée d'exécution"),
    (
        "help_table.detail.exe.body",
        "Le chemin complet du fichier du programme sur le disque. Il indique d'où vient le programme : un dossier système, un dossier d'application ou un dossier temporaire.\n\nUn point d'interrogation signifie qu'il n'a pas pu être lu (droits insuffisants, ou processus terminé).",
    ),
    ("help_table.detail.exe.title", "Chemin de l'exécutable"),
    (
        "help_table.detail.ids.body",
        "Le premier numéro est le PID de ce processus. Le second est celui de son parent : le processus qui l'a lancé. Un tiret signifie qu'il n'y en a pas.\n\nSélectionnez le parent dans la vue en arbre pour voir ce qui a lancé ce programme.",
    ),
    (
        "help_table.detail.ids.title",
        "Numéros de processus (PID et parent)",
    ),
    (
        "help_table.detail.memory.body",
        "La mémoire résidente est la RAM que le processus occupe à l'instant. La mémoire virtuelle est l'espace d'adressage qu'il a réservé, souvent bien plus grand que son usage réel.\n\nUne grande taille virtuelle n'est pas un problème en soi ; surveillez la taille résidente et son évolution.",
    ),
    (
        "help_table.detail.memory.title",
        "Mémoire : résidente et virtuelle",
    ),
    (
        "help_table.detail.started.body",
        "Le moment où le processus a démarré, à l'heure locale. Un démarrage récent pour un programme que vous n'avez pas lancé est une bonne raison de regarder de plus près.",
    ),
    ("help_table.detail.started.title", "Heure de démarrage"),
    (
        "help_table.diag.activity.body",
        "La charge en direct de tout l'ordinateur : le processeur (total et cœur par cœur), la mémoire et le swap, les disques et le réseau. Les chiffres sont rafraîchis avec la table des processus.",
    ),
    ("help_table.diag.activity.title", "Diagnostic : activité"),
    (
        "help_table.diag.ai.body",
        "Le fournisseur d'IA choisi dans les réglages, et s'il est configuré et joignable.\n\nRien sur vos processus ne lui est envoyé tant que vous ne cliquez pas vous-même sur un bouton d'analyse.",
    ),
    ("help_table.diag.ai.title", "Diagnostic : fournisseur d'IA"),
    (
        "help_table.diag.capabilities.body",
        "Quelles mesures KernelPulse peut effectuer sur cet ordinateur : disponible, partiellement disponible ou indisponible, avec la raison.\n\nCertaines mesures sont limitées sans droits d'administrateur, par exemple le détail des programmes d'autres utilisateurs ; la raison l'indique. Rien n'est en panne quand une mesure est limitée. Quand le collecteur tourne, une ligne qui dépend des droits dit que le collecteur mesure avec ses propres droits. Windows ne donne les températures qu'aux administrateurs.",
    ),
    (
        "help_table.diag.capabilities.title",
        "Diagnostic : capacités",
    ),
    (
        "help_table.diag.collector.body",
        "Le collecteur est le petit programme d'arrière-plan qui enregistre l'historique, même fenêtre fermée. Ce bloc indique s'il tourne (ou pourquoi non : arrêté, d'une autre version, ou refusé parce que ce n'est pas le programme attendu), quand il a mesuré pour la dernière fois, combien de processeur et de mémoire il utilise, et tout avertissement, comme un historique qui ne peut pas être écrit ou un démarrage automatique modifié.\n\nSans lui, la fenêtre mesure seule, pour l'affichage uniquement : rien n'est ajouté à l'historique. Ce bloc est en direct, comme celui de l'activité : il se fige quand l'affichage est en pause.",
    ),
    ("help_table.diag.collector.title", "Diagnostic : collecteur"),
    (
        "help_table.diag.database.body",
        "Le fichier qui contient l'historique : sa taille et la date du dernier nettoyage automatique. La durée de conservation se règle dans les réglages ; les données plus anciennes sont supprimées automatiquement.",
    ),
    (
        "help_table.diag.database.title",
        "Diagnostic : base d'historique",
    ),
    (
        "help_table.diag.inventory.body",
        "Ce que KernelPulse lit sur cet ordinateur à chaque ouverture de cet onglet ou clic sur Relire : son nom, le système, le processeur, la mémoire, les disques, les cartes réseau et la carte graphique.\n\nCela reste sur cet ordinateur, sauf si vous copiez le rapport pour le partager vous-même.\n\nLa date en haut de l'onglet dit quand le matériel, les capacités, la base et les notifications ont été lus ; l'activité et le collecteur sont en direct. Une lecture qui dure plus de 20 secondes est abandonnée, et après deux d'entre elles il faut redémarrer KernelPulse pour relire.",
    ),
    ("help_table.diag.inventory.title", "Diagnostic : matériel"),
    (
        "help_table.diag.notifications.body",
        "Ce que KernelPulse a fait de ses notifications de bureau depuis le démarrage du collecteur : combien ont été envoyées, combien de problèmes ont été regroupés dans un récapitulatif, combien d'alertes critiques ont été différées pendant la période de grâce du démarrage, et combien ont été supprimées, avec la raison.\n\nLe collecteur écrit ces totaux une fois par heure : les chiffres peuvent avoir jusqu'à une heure de retard ; sans collecteur en marche, il n'y en a pas encore.\n\nL'historique des anomalies est aussi écrit par le collecteur par lots : une anomalie récente peut apparaître en retard, jusqu'au délai d'écriture réglé dans les paramètres. Les anomalies passées y sont regroupées par nom de programme, car l'historique ne garde pas de chemin de fichier.",
    ),
    (
        "help_table.diag.notifications.title",
        "Diagnostic : notifications",
    ),
    (
        "help_table.ignore.body",
        "Ignorer un programme demande à KernelPulse de ne plus signaler un type d'anomalie pour lui, ou tous les types sauf l'usurpation de nom. Quand une même alerte regroupe plusieurs programmes (des nouvelles applications d'un même dossier, par exemple), seul le programme choisi quitte le groupe et les autres restent signalés. L'alerte disparaît aussitôt, et le programme reste ignoré.\n\nLa règle est liée au chemin du fichier du programme et à son éditeur s'il est signé, ou à son empreinte (le SHA-256 du fichier) sinon. Elle n'est jamais liée au nom seul : un autre fichier du même nom, ou le même fichier remplacé par un autre, est de nouveau signalé.\n\nVous pouvez retirer une règle à tout moment dans la liste des programmes ignorés.",
    ),
    ("help_table.ignore.title", "Ignorer un programme"),
];
