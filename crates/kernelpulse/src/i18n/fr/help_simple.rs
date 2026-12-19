//! French catalog, domain `help_simple`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "help_simple.badges.body",
        "Vérifié : le programme porte une signature valide, vous savez donc qui l'a publié. Cela ne veut pas dire que le programme est sûr.\n\nNon signé : le programme ne porte aucune signature. C'est courant pour les petits programmes ou ceux faits maison, et ce n'est pas un signe de danger en soi.\n\nVia paquet : le programme a été installé par un magasin d'applications de votre système. Inconnu : on ne sait rien de son éditeur.\n\nKernelPulse ne rend aucun verdict et n'est pas un antivirus. En cas de doute sur un programme, analysez-le avec votre antivirus.",
    ),
    ("help_simple.badges.title", "Pastilles Vérifié et Non signé"),
    (
        "help_simple.empty.alerts_reminder",
        "Rien à signaler ne veut pas dire que tout est sûr : KernelPulse n'est pas un antivirus. Gardez le vôtre activé.",
    ),
    (
        "help_simple.empty.apps",
        "Aucune application à afficher pour l'instant : la liste se remplit dès la première lecture.",
    ),
    (
        "help_simple.impact.body",
        "L'impact indique le poids d'une application sur votre ordinateur en ce moment.\n\n<low> : elle consomme peu. <medium> : elle consomme une part sensible, à partir de <cpu_medium> % du processeur ou de <mem_medium> % de la mémoire. <high> : elle consomme beaucoup, à partir de <cpu_high> % du processeur ou de <mem_high> % de la mémoire.\n\nUn impact élevé n'est pas un problème en soi : un jeu ou une exportation vidéo est fait pour consommer beaucoup. Si votre ordinateur semble lent, regardez d'abord les applications marquées <high>.",
    ),
    ("help_simple.impact.title", "Niveaux d'impact"),
    (
        "help_simple.next.action_failed",
        "Patientez un instant puis réessayez. Si cela échoue encore, fermez le programme depuis sa propre fenêtre.",
    ),
    (
        "help_simple.next.action_needs_name",
        "Copiez le nom depuis le titre de cette fenêtre pour éviter les fautes de frappe.",
    ),
    (
        "help_simple.next.action_permission_denied",
        "Pour agir dessus, lancez KernelPulse avec les droits d'administrateur, ou fermez le programme depuis sa propre fenêtre.",
    ),
    (
        "help_simple.next.action_pid_reused",
        "La liste se met à jour toute seule : vérifiez que c'est bien le programme voulu, puis réessayez.",
    ),
    (
        "help_simple.next.action_process_gone",
        "Rien à faire : le programme est déjà fermé.",
    ),
    (
        "help_simple.next.action_unsupported",
        "Utilisez la fenêtre du programme, ou le gestionnaire de tâches de votre système.",
    ),
    (
        "help_simple.next.ai_cli_failed",
        "Vérifiez que la commande claude fonctionne dans un terminal, ou choisissez un autre fournisseur dans Paramètres, Analyse IA.",
    ),
    (
        "help_simple.next.ai_invalid_key",
        "Ouvrez Paramètres, Analyse IA, et saisissez de nouveau la clé.",
    ),
    (
        "help_simple.next.ai_malformed",
        "Réessayez dans un instant. Si cela se répète, choisissez un autre fournisseur dans Paramètres, Analyse IA.",
    ),
    (
        "help_simple.next.ai_network",
        "Vérifiez votre connexion internet, puis réessayez.",
    ),
    (
        "help_simple.next.ai_no_key",
        "Ajoutez une clé dans Paramètres, Analyse IA, ou choisissez Claude Code, qui n'en demande pas.",
    ),
    (
        "help_simple.next.ai_not_installed",
        "Installez Claude Code, ou choisissez un autre fournisseur dans Paramètres, Analyse IA.",
    ),
    (
        "help_simple.next.ai_rate_limited",
        "Patientez une minute, puis réessayez.",
    ),
    (
        "help_simple.next.ai_refused",
        "Reformulez votre question, ou choisissez un autre fournisseur dans Paramètres, Analyse IA.",
    ),
    (
        "help_simple.next.ai_thread_stopped",
        "Envoyez de nouveau votre demande.",
    ),
    (
        "help_simple.next.ai_timeout",
        "Réessayez : une connexion lente peut en être la cause.",
    ),
    (
        "help_simple.next.collector_absent",
        "Cliquez sur « Démarrer le collecteur » en haut de la fenêtre.",
    ),
    (
        "help_simple.next.collector_rejected",
        "Un autre programme répond à la place du collecteur : fermez-le, ou réinstallez KernelPulse depuis sa page officielle, puis relancez KernelPulse.",
    ),
    (
        "help_simple.next.diagnostic_partial",
        "L'usage normal ne demande pas les droits d'administrateur : ces mesures sont facultatives, et certaines peuvent ne pas exister sur cet ordinateur (par exemple, pas de capteur de température). Si vous les voulez quand même, lancez KernelPulse en tant qu'administrateur pour une seule session ; le collecteur garde ses propres droits.",
    ),
    (
        "help_simple.next.history_unavailable",
        "Libérez de l'espace disque et vérifiez que le dossier de l'historique est accessible en écriture, puis relancez KernelPulse. La vue en direct continue de fonctionner.",
    ),
    (
        "help_simple.next.ignore_failed",
        "Vérifiez que le fichier des réglages est accessible en écriture (espace disque, droits d'accès), puis réessayez.",
    ),
    (
        "help_simple.next.keyring_failed",
        "Vérifiez que le trousseau de votre système est déverrouillé et disponible, puis réessayez. En attendant, vous pouvez donner la clé par une variable d'environnement.",
    ),
    (
        "help_simple.next.partial_result",
        "Patientez un instant puis réessayez sur les programmes restants : certains se sont peut-être fermés ou appartiennent à un autre utilisateur.",
    ),
    (
        "help_simple.next.purge_failed",
        "Vérifiez que le fichier d'historique n'est pas utilisé par un autre programme et que le disque n'est pas plein, puis réessayez.",
    ),
    (
        "help_simple.next.retention_reload_failed",
        "Relancez le collecteur pour qu'il prenne en compte les nouveaux réglages.",
    ),
    (
        "help_simple.next.settings_save_failed",
        "Vérifiez que le fichier des réglages est accessible en écriture (espace disque, droits d'accès), puis réessayez.",
    ),
    (
        "help_simple.timeline.body",
        "La ligne de temps montre la période choisie dans la liste au-dessus (une heure au départ) : processeur, mémoire et disque (le panneau réseau reste vide pour l'instant : aucun historique réseau n'est enregistré). Cliquez pour choisir un instant, faites glisser pour choisir une période, double-cliquez pour revenir à toute la période. La liste propose des périodes de 5 minutes à 30 jours ; une période plus longue que l'historique conservé est grisée. La bande à côté de la liste montre plus d'historique : faites glisser son cadre pour déplacer la période, ou les bords du cadre pour la redimensionner.\n\nLe collecteur la remplit : un petit programme d'arrière-plan qui continue d'enregistrer même fenêtre fermée. Si la ligne de temps est vide, le collecteur n'est probablement pas lancé, et l'écran vous dit comment le démarrer.",
    ),
    ("help_simple.timeline.title", "La ligne de temps"),
];
