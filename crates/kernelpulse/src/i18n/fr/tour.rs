//! French catalog, domain `tour`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("tour.card.name", "Visite guidée, étape"),
    ("tour.card.of", "sur"),
    ("tour.finish", "Terminer"),
    ("tour.next", "Suivant"),
    (
        "tour.offer.body",
        "KernelPulse peut vous faire le tour en 2 minutes environ. La visite ne fait que montrer l'écran : elle ne ferme aucun programme et n'envoie rien. Vous pouvez la revoir à tout moment depuis le menu Aide.",
    ),
    ("tour.offer.later", "Plus tard"),
    ("tour.offer.never", "Ne plus proposer"),
    ("tour.offer.start", "Faire la visite guidée (2 min)"),
    ("tour.offer.title", "Une petite visite guidée ?"),
    ("tour.previous", "Précédent"),
    ("tour.skip", "Passer"),
    (
        "tour.step.ai.body",
        "Une IA peut expliquer un processus : un clic donne une fiche courte, puis vous posez d'autres questions. La clé d'API reste dans le trousseau et rien n'est envoyé avant votre clic sur Analyser. Vous pouvez lire le dossier avant.",
    ),
    ("tour.step.ai.title", "Analyse par IA (facultative)"),
    (
        "tour.step.alerts.body",
        "Les comportements inhabituels apparaissent ici en langage clair. Utilisez Ignorer à l'avenir pour ce que vous connaissez. KernelPulse n'est pas un antivirus : gardez le vôtre activé.",
    ),
    ("tour.step.alerts.title", "Alertes"),
    (
        "tour.step.apps.body",
        "Les applications sont listées avec leur impact (processeur et mémoire). Cliquez sur un en-tête pour trier, sur une ligne pour voir qui l'édite et ce qu'elle fait, ou ouvrez le menu de la ligne : priorité, événements, etc.",
    ),
    ("tour.step.apps.title", "Vos applications"),
    (
        "tour.step.close.body",
        "Cliquez sur une application, puis sur Fermer dans sa fiche. Une confirmation précède toujours l'action. Cette visite ne ferme rien.",
    ),
    ("tour.step.close.title", "Fermer une application"),
    (
        "tour.step.help.body",
        "Appuyez sur F1 ou ouvrez le menu Aide pour une explication de chaque écran. Les icônes ? près des titres expliquent chaque partie, et le menu permet de revoir cette visite.",
    ),
    ("tour.step.help.title", "L'aide à portée de main"),
    (
        "tour.step.history.body",
        "Courbes du processeur et de la mémoire, des 5 dernières minutes aux 30 derniers jours. Les mesures encore en mémoire sont incluses : le graphique va jusqu'à maintenant. Choisissez une période en haut.",
    ),
    ("tour.step.history.title", "Historique et courbes"),
    (
        "tour.step.kill.body",
        "Sélectionnez une ligne, puis appuyez sur Terminer. Une confirmation précède toujours l'action ; pour un processus système protégé, vous devez saisir son nom. Cette visite ne ferme rien.",
    ),
    ("tour.step.kill.title", "Fermer un processus en sécurité"),
    (
        "tour.step.meters.body",
        "En haut, le processeur (par cœur), la mémoire et le swap se mettent à jour en direct, avec un graphique des dernières minutes. Ce ne sont que des mesures : rien ici ne modifie votre ordinateur.",
    ),
    ("tour.step.meters.title", "Jauges système en direct"),
    (
        "tour.step.problems.body",
        "Les comportements inhabituels sont listés ici, avec la raison. Utilisez Ignorer… pour ne plus être alerté d'un programme que vous connaissez. KernelPulse n'est pas un antivirus : il ne dit jamais qu'un programme est sûr ou malveillant.",
    ),
    ("tour.step.problems.title", "Problèmes"),
    (
        "tour.step.retention.body",
        "Dans Paramètres, choisissez la durée de conservation de l'historique et la fréquence d'écriture sur disque. Appuyez sur F1 partout pour l'aide ; la visite se revoit depuis le menu Aide.",
    ),
    (
        "tour.step.retention.title",
        "Écriture, conservation et aide",
    ),
    (
        "tour.step.table.body",
        "Chaque ligne est un programme en cours. Cliquez sur un en-tête pour trier, tapez dans le filtre pour chercher, ouvrez Colonnes pour choisir l'affichage. Les icônes ? expliquent chaque colonne.",
    ),
    ("tour.step.table.title", "Le tableau des processus"),
    (
        "tour.step.timeline.body",
        "Un graphique de la période que vous choisissez (une heure au départ) : à quel point l'ordinateur était sollicité, et quand. Pointez-le pour voir quelle application en a le plus utilisé à ce moment.",
    ),
    ("tour.step.timeline.title", "La ligne de temps"),
    (
        "tour.step.welcome.body",
        "KernelPulse montre ce que fait votre ordinateur. Choisissez votre langue (FR | EN) et votre mode (Simple | Avancé) dans la barre du haut : la visite s'adapte. La visite ne modifie rien sur votre ordinateur.",
    ),
    ("tour.step.welcome.title", "Bienvenue dans KernelPulse"),
];
