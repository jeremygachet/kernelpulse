//! French catalog, domain `ai`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    ("ai.analyze", "Analyser {name}"),
    (
        "ai.answer",
        "Réponse — {model} — {input} jetons en entrée / {output} en sortie",
    ),
    ("ai.ask", "Poser une autre question sur {name}"),
    (
        "ai.ask_disabled",
        "Écrivez d'abord une question. Le fournisseur doit être configuré dans Paramètres, Analyse IA.",
    ),
    ("ai.brief", "En bref"),
    ("ai.copy", "Copier la réponse"),
    ("ai.copy_code", "Copier"),
    (
        "ai.cost",
        "Question {n} sur {max}. Chaque question renvoie le dossier et toute la conversation (≈ {tokens} jetons) : le coût augmente à chaque fois.",
    ),
    ("ai.details", "Détails"),
    ("ai.dossier", "Voir ce qui sera envoyé (≈ {n} jetons)"),
    (
        "ai.dossier_note",
        "Voici le dossier complet, mis en forme pour la lecture : les balises techniques autour des valeurs copiées de votre ordinateur sont remplacées par un surlignage. KernelPulse y ajoute ses consignes fixes et, après la première analyse, la conversation. « Texte exact » montre tout, tel que c'est envoyé.",
    ),
    (
        "ai.ended",
        "Ce processus est terminé. Le dossier le décrit tel qu'il était.",
    ),
    (
        "ai.error.cli_failed",
        "La commande Claude Code a échoué : {detail}",
    ),
    (
        "ai.error.invalid_key",
        "Le fournisseur a refusé la clé API.",
    ),
    (
        "ai.error.malformed",
        "Le fournisseur a renvoyé une réponse inattendue : {detail}",
    ),
    ("ai.error.network", "Erreur réseau : {detail}"),
    (
        "ai.error.no_key",
        "Aucune clé API n'est disponible pour ce fournisseur.",
    ),
    (
        "ai.error.not_installed",
        "Claude Code n'est pas installé (la commande claude est introuvable).",
    ),
    (
        "ai.error.rate_limited",
        "La limite de requêtes du fournisseur est atteinte.",
    ),
    (
        "ai.error.refused",
        "Le fournisseur a refusé la requête : {detail}",
    ),
    (
        "ai.error.timeout",
        "Le fournisseur n'a pas répondu à temps.",
    ),
    ("ai.failed", "Échec de l'analyse : {error}"),
    (
        "ai.gone",
        "Le processus {pid} n'existe plus. Choisissez un autre processus dans le tableau.",
    ),
    ("ai.intro", "Fournisseur : {provider}."),
    (
        "ai.limit",
        "La limite de {max} questions est atteinte : chaque question renvoie toute la conversation, ce qui coûte de plus en plus cher. Cliquez sur « Nouvelle analyse » pour continuer.",
    ),
    ("ai.model_default", "par défaut"),
    ("ai.new_analysis", "Nouvelle analyse"),
    (
        "ai.new_analysis_hint",
        "Relit les mesures actuelles et vide la conversation. Une demande en cours est abandonnée : sa réponse ne sera pas affichée. Avec un fournisseur par API (Claude, Gemini), elle ne peut pas être interrompue : la prochaine analyse devra peut-être attendre sa fin. N'envoie rien.",
    ),
    (
        "ai.no_cli",
        "Claude Code n'est pas installé. Installez-le ou choisissez un autre fournisseur dans Paramètres, Analyse IA.",
    ),
    (
        "ai.no_key",
        "Aucune clé API n'est disponible pour ce fournisseur. Ajoutez-en une dans Paramètres, Analyse IA.",
    ),
    (
        "ai.pick",
        "Choisissez un processus : clic droit dans la table puis « Analyser avec l'IA », ou bouton du panneau de détail.",
    ),
    ("ai.plan", "Modèle {model}, effort {effort}."),
    (
        "ai.plan_cli",
        "Modèle choisi par Claude Code ; KernelPulse ne règle pas son effort.",
    ),
    (
        "ai.plan_no_effort",
        "Modèle {model} ; KernelPulse ne règle pas l'effort de ce fournisseur.",
    ),
    ("ai.preparing", "Préparation du dossier…"),
    (
        "ai.question_hint",
        "ex. Pourquoi consomme-t-il autant de mémoire depuis ce matin ?",
    ),
    ("ai.refresh", "Rafraîchir le dossier"),
    (
        "ai.report",
        "Rapport pour {who} — {model} — {input} jetons en entrée / {output} en sortie",
    ),
    ("ai.running", "Analyse en cours… {n} s"),
    ("ai.send", "Envoyer"),
    (
        "ai.send_disabled",
        "Le dossier doit être prêt et le fournisseur configuré dans Paramètres, Analyse IA.",
    ),
    ("ai.sent.answer", "Réponse précédente"),
    ("ai.sent.dossier", "Dossier"),
    ("ai.sent.instructions", "Consignes de KernelPulse"),
    ("ai.sent.question", "Votre question"),
    ("ai.stopping_previous", "Arrêt de la demande précédente…"),
    ("ai.subject_caption.machine", "la machine"),
    ("ai.suggest.close", "Puis-je le fermer sans risque ?"),
    ("ai.suggest.memory", "Pourquoi autant de mémoire ?"),
    ("ai.suggest.startup", "Comment l'empêcher de démarrer ?"),
    (
        "ai.suggestion_hint",
        "Remplit la zone de question. N'envoie rien.",
    ),
    ("ai.suggestions", "Suggestions :"),
    ("ai.target", "Cible : {label}"),
    (
        "ai.thread_stopped",
        "l'analyse s'est arrêtée de façon inattendue",
    ),
    ("ai.title", "Analyse IA d'un processus"),
    ("ai.view.exact", "Texte exact"),
    ("ai.view.readable", "Lisible"),
    (
        "ai.waiting_previous",
        "La demande abandonnée ne peut pas être interrompue. Vous pourrez relancer l'analyse à sa fin, dans {minutes} minutes au plus ({seconds} s écoulées).",
    ),
    ("ai.you", "Vous"),
];
