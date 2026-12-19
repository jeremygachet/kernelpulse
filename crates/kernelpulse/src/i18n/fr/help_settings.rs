//! French catalog, domain `help_settings`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "help_settings.ai.body",
        "KernelPulse peut demander à une IA d'expliquer un processus. Choisissez un fournisseur : l'API Claude ou l'API Gemini (chacune demande une clé d'API), ou Claude Code, qui utilise l'outil en ligne de commande installé sur votre ordinateur.\n\nLa clé d'API est conservée dans le trousseau de votre système. Elle n'est jamais écrite dans un fichier sur le disque et n'apparaît jamais dans les journaux. Une variable d'environnement n'est utilisée que si aucune clé n'est enregistrée.\n\nRien n'est envoyé tant que vous ne cliquez pas sur « Analyser », puis sur « Envoyer » pour chaque question. Avant cela, vous pouvez lire le dossier : c'est le contexte masqué, avec les secrets des lignes de commande et les noms d'utilisateur cachés. « Texte exact » montre exactement ce qui est envoyé. Chaque question renvoie le même dossier et toute la conversation. « Nouvelle analyse » abandonne une demande en cours et sa réponse n'est pas affichée. Claude Code est arrêté aussitôt. Une demande à Claude ou à Gemini ne peut pas être interrompue : la prochaine analyse attend alors sa fin, 10 minutes au plus pour Claude et 2 minutes pour Gemini, et l'écran le dit.\n\nL'IA peut se tromper. Considérez sa réponse comme un avis à vérifier, jamais comme un verdict, et ne désactivez jamais une protection à cause d'elle. KernelPulse n'est pas un antivirus.",
    ),
    (
        "help_settings.ai.helper",
        "Rien n'est envoyé tant que vous n'avez pas cliqué. Seuls le dossier masqué, que vous pouvez lire d'abord, et vos questions quittent votre ordinateur, et la clé d'API reste dans le trousseau du système. Une IA peut se tromper.",
    ),
    ("help_settings.ai.title", "Fournisseur d'IA et clé"),
    (
        "help_settings.appearance.body",
        "Langue : Automatique suit votre système ; l'anglais et le français s'appliquent tout de suite, sans redémarrage.\n\nThème : Système suit le réglage clair ou sombre de votre ordinateur ; Clair et Sombre en imposent un.\n\nTaille du texte : agrandit ou réduit tous les textes de l'application. Augmentez-la si l'interface est difficile à lire ; elle change quand vous relâchez le curseur.",
    ),
    (
        "help_settings.appearance.helper",
        "La langue, le thème et la taille du texte changent l'aspect de KernelPulse, jamais ce qu'il mesure.",
    ),
    ("help_settings.appearance.title", "Aspect et langue"),
    (
        "help_settings.collector.body",
        "Le collecteur est le petit programme d'arrière-plan qui mesure votre ordinateur. Il démarre avec votre session : l'historique continue donc de s'enrichir même quand la fenêtre est fermée.\n\nLa réactivité règle trois valeurs d'un coup : la fréquence d'actualisation de la fenêtre, la fréquence à laquelle une mesure est enregistrée pour l'onglet Historique, et la durée des graphes en direct. Les réglages avancés les montrent une par une, avec le nombre de processus les plus actifs enregistrés à chaque fois ; des valeurs différentes de celles d'un cran s'affichent comme Personnalisé.\n\nDes intervalles plus courts et davantage de processus donnent plus de détail mais consomment plus de processeur et d'espace disque. Les valeurs par défaut sont choisies pour rester léger.",
    ),
    (
        "help_settings.collector.helper",
        "La fréquence à laquelle KernelPulse observe votre ordinateur et ce qu'il garde. Le collecteur démarre avec votre session ; des intervalles plus courts coûtent plus de processeur et de disque.",
    ),
    (
        "help_settings.collector.title",
        "Collecteur et échantillonnage",
    ),
    (
        "help_settings.flush.body",
        "Le délai d'écriture se règle sous « Écriture sur disque », dans les réglages avancés de l'historique. Cette section explique le délai, ce qu'un plantage peut coûter, et propose un bouton Écrire maintenant. Un lien sous les réglages de collecte y mène directement.",
    ),
    ("help_settings.flush.title", "Écrire sur le disque"),
    (
        "help_settings.notifications.body",
        "KernelPulse peut afficher une notification de bureau quand il trouve un problème, même fenêtre fermée : c'est le collecteur qui l'envoie.\n\nNiveau : Silencieux n'avertit que des noms de programme suspects (usurpation possible : un programme qui n'est peut-être pas ce que son nom prétend) et des alertes de sécurité au démarrage. Équilibré ajoute les problèmes critiques, avec une limite du nombre de bulles et un seul récapitulatif pour le reste. Détaillé ajoute aussi les problèmes de niveau attention, avec la même limite et le même récapitulatif.\n\nDans les réglages avancés, vous pouvez désactiver un type de problème. Les noms de programme suspects ne peuvent pas être désactivés un par un.\n\nLa suspension retient les notifications pendant une heure ou jusqu'à demain. Elle ne retient jamais les noms de programme suspects ni les alertes de sécurité au démarrage.\n\nL'interrupteur général arrête tout, alertes d'usurpation et de sécurité comprises : laissez-le activé sauf si vous ne voulez vraiment aucune notification. L'onglet Problèmes liste toujours tout.\n\nUne notification est un indice, pas un verdict. KernelPulse n'est pas un antivirus : faites analyser un programme suspect par votre antivirus.",
    ),
    (
        "help_settings.notifications.helper",
        "Choisissez à quel point KernelPulse vous interrompt. La suspension ne retient jamais les noms de programme suspects ni les alertes de sécurité au démarrage ; couper l'interrupteur général les arrête aussi.",
    ),
    (
        "help_settings.notifications.title",
        "Notifications de bureau",
    ),
    (
        "help_settings.retention.body",
        "L'historique est conservé à trois niveaux de détail, et chaque niveau a sa propre durée.\n\nLes échantillons bruts sont les plus fins, pris toutes les quelques secondes, et sont gardés le moins longtemps. Les moyennes par minute sont condensées à partir des bruts et gardées plus longtemps. Les moyennes par heure sont les plus compactes et gardées le plus longtemps. Le détail ancien est condensé puis supprimé, ce qui garde le fichier petit.\n\nLe plafond de taille est une limite stricte : quand le fichier la dépasserait, les données les plus anciennes sont supprimées en premier, quelles que soient les durées.\n\nL'estimation indique la taille que l'historique devrait atteindre une fois plein avec vos réglages. C'est une estimation, pas une promesse. Un préréglage est un point de départ ; modifier une valeur bascule en Personnalisé.\n\nConserver moins d'historique supprime des données au prochain nettoyage : KernelPulse demande d'abord une confirmation.",
    ),
    (
        "help_settings.retention.helper",
        "Combien de temps chaque niveau de détail (brut, par minute, par heure) est conservé, et le plafond de taille. L'estimation indique ce que pèsera l'historique.",
    ),
    ("help_settings.retention.title", "Conserver l'historique"),
];
