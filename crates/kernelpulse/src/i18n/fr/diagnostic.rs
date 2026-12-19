//! French catalog, domain `diagnostic`: (key, text) pairs sorted by key.

pub const ENTRIES: &[(&str, &str)] = &[
    (
        "diagnostic.activity.none",
        "Pas encore mesuré : aucun relevé n'est arrivé",
    ),
    ("diagnostic.activity.title", "Activité"),
    ("diagnostic.ai.check", "Vérifier"),
    ("diagnostic.ai.checking", "Vérification..."),
    ("diagnostic.ai.configured", "Configuré, pas encore vérifié"),
    ("diagnostic.ai.not_configured", "Non configuré"),
    ("diagnostic.ai.provider", "Fournisseur : {name}"),
    ("diagnostic.ai.reachable", "Joignable ({detail})"),
    ("diagnostic.ai.reading", "Lecture de la configuration..."),
    ("diagnostic.ai.title", "Fournisseur d'IA"),
    ("diagnostic.ai.unreachable", "Injoignable : {error}"),
    (
        "diagnostic.ai.worker_stopped",
        "la vérification s'est arrêtée de façon inattendue",
    ),
    ("diagnostic.cap.available", "Disponible"),
    ("diagnostic.cap.partial", "Limité"),
    ("diagnostic.cap.unavailable", "Indisponible"),
    ("diagnostic.cap.unknown", "Non connu"),
    ("diagnostic.capabilities.title", "Capacités"),
    (
        "diagnostic.collector.absent",
        "Collecteur arrêté \u{2014} données en direct uniquement",
    ),
    (
        "diagnostic.collector.connecting",
        "Recherche du collecteur\u{2026}",
    ),
    (
        "diagnostic.collector.consumption",
        "Consommation du collecteur : CPU {cpu} %, mémoire {mem}",
    ),
    ("diagnostic.collector.delay", "Retard : {secs} s"),
    (
        "diagnostic.collector.fixed",
        "Données figées (aucun collecteur)",
    ),
    (
        "diagnostic.collector.last_sample",
        "Dernier échantillon : il y a {age} s",
    ),
    (
        "diagnostic.collector.no_status",
        "Collecteur connecté, son état n'est pas encore arrivé",
    ),
    (
        "diagnostic.collector.refused",
        "Collecteur refusé \u{2014} programme inattendu, l'interface mesure par elle-même",
    ),
    (
        "diagnostic.collector.running",
        "Collecteur actif (PID {pid})",
    ),
    (
        "diagnostic.collector.store_error",
        "Historique non écrit : {error}",
    ),
    ("diagnostic.collector.title", "Collecteur"),
    ("diagnostic.copied", "Rapport copié"),
    ("diagnostic.copy_report", "Copier le rapport de diagnostic"),
    (
        "diagnostic.cpu.breakdown",
        "Temps CPU : utilisateur {user} %, système {system} %, attente E/S {iowait} %, interruptions {irq} %, volé {steal} %, inactif {idle} %",
    ),
    (
        "diagnostic.cpu.breakdown_none",
        "Répartition du temps CPU : non disponible sur ce système",
    ),
    ("diagnostic.cpu.core", "CPU {n}"),
    ("diagnostic.db.last_purge", "Dernière purge : {when}"),
    ("diagnostic.db.never", "jamais"),
    (
        "diagnostic.db.no_file",
        "pas encore de fichier d'historique",
    ),
    ("diagnostic.db.size", "Taille : {size}"),
    ("diagnostic.db.title", "Base d'historique"),
    (
        "diagnostic.db.unreadable",
        "Non mesuré : la base n'a pas pu être lue ({error})",
    ),
    (
        "diagnostic.disks.io",
        "Débit des disques : lecture {read}, écriture {write}",
    ),
    (
        "diagnostic.disks.usage",
        "{mount} : {free} libres sur {total}",
    ),
    (
        "diagnostic.inv.cores",
        "{physical} cœurs physiques, {logical} CPU logiques",
    ),
    (
        "diagnostic.inv.cores_none",
        "Cœurs : non mesuré (aucun chiffre du système)",
    ),
    ("diagnostic.inv.cpu", "Processeur : {name}"),
    (
        "diagnostic.inv.disk",
        "Disque : {name} ({mount}, {fs}, {size})",
    ),
    ("diagnostic.inv.disk_none", "Disque : aucun trouvé"),
    ("diagnostic.inv.freq", "Fréquence maximale : {mhz} MHz"),
    (
        "diagnostic.inv.freq_none",
        "Fréquence maximale : non mesurée (aucun chiffre du système)",
    ),
    ("diagnostic.inv.gpu", "Graphique : {name}"),
    (
        "diagnostic.inv.gpu_none",
        "Graphique : aucune information disponible",
    ),
    (
        "diagnostic.inv.gpu_vram",
        "Graphique : {name} ({vram} de mémoire vidéo)",
    ),
    ("diagnostic.inv.host", "Ordinateur : {name}"),
    ("diagnostic.inv.kernel", "Noyau : {name}"),
    ("diagnostic.inv.memory", "Mémoire : {mem}, swap {swap}"),
    (
        "diagnostic.inv.memory_none",
        "Mémoire : non mesurée (aucun chiffre du système)",
    ),
    ("diagnostic.inv.net", "Interface réseau : {name}"),
    (
        "diagnostic.inv.net_mac",
        "Interface réseau : {name} ({mac})",
    ),
    (
        "diagnostic.inv.net_none",
        "Interface réseau : aucune trouvée",
    ),
    ("diagnostic.inv.os", "Système : {name}"),
    ("diagnostic.inventory.title", "Matériel"),
    ("diagnostic.live", "Activité et collecteur : en direct."),
    ("diagnostic.mem.available", "Disponible sans swap : {size}"),
    ("diagnostic.mem.cache", "Cache et tampons : {size}"),
    (
        "diagnostic.mem.cache_none",
        "Cache et tampons : non mesuré (aucun chiffre du système)",
    ),
    ("diagnostic.mem.swap", "Swap : {used} sur {total}"),
    (
        "diagnostic.mem.swap_io",
        "Trafic de swap : entrant {sin}, sortant {sout}",
    ),
    (
        "diagnostic.mem.swap_io_none",
        "Trafic de swap : non mesuré (aucun chiffre du système)",
    ),
    (
        "diagnostic.mem.used",
        "Mémoire utilisée : {used} sur {total}",
    ),
    (
        "diagnostic.metric.access.camera",
        "Utilisation de la caméra par programme",
    ),
    (
        "diagnostic.metric.access.location",
        "Utilisation de la position par programme",
    ),
    (
        "diagnostic.metric.access.microphone",
        "Utilisation du micro par programme",
    ),
    (
        "diagnostic.metric.collector.history",
        "Enregistrement de l'historique",
    ),
    (
        "diagnostic.metric.cpu.breakdown",
        "Répartition du temps CPU",
    ),
    ("diagnostic.metric.gpu.usage", "Utilisation du GPU"),
    (
        "diagnostic.metric.io.other_users",
        "Activité disque des programmes des autres utilisateurs",
    ),
    (
        "diagnostic.metric.net.connections",
        "Connexions réseau par programme",
    ),
    (
        "diagnostic.metric.sensors.temperature",
        "Capteurs de température",
    ),
    ("diagnostic.metric.unknown", "Mesure {key}"),
    ("diagnostic.net.rate", "{name} : reçu {rx}, envoyé {tx}"),
    (
        "diagnostic.not_measured",
        "non mesuré (aucune réponse du système)",
    ),
    ("diagnostic.notify.deferred", "Différées : {n}"),
    (
        "diagnostic.notify.empty",
        "Pas encore de statistiques de notifications. Le collecteur les écrit une fois par heure : soit il ne tourne pas, soit il a démarré il y a moins d'une heure.",
    ),
    (
        "diagnostic.notify.grouped",
        "Regroupées dans un récapitulatif : {n}",
    ),
    (
        "diagnostic.notify.period",
        "Totaux depuis {since}, écrits à {updated} (une fois par heure).",
    ),
    (
        "diagnostic.notify.reason.cooldown",
        "trop tôt après la précédente de ce genre",
    ),
    (
        "diagnostic.notify.reason.episode",
        "déjà notifiée pour cet épisode",
    ),
    (
        "diagnostic.notify.reason.grace_ended",
        "épisode terminé avant la fin de la période de grâce du démarrage",
    ),
    (
        "diagnostic.notify.reason.kind_muted",
        "genre désactivé, ou niveau Silencieux",
    ),
    (
        "diagnostic.notify.reason.severity",
        "sous le niveau de notification",
    ),
    (
        "diagnostic.notify.reason.snoozed",
        "notifications suspendues",
    ),
    ("diagnostic.notify.reason.unknown", "autre raison ({key})"),
    ("diagnostic.notify.reason_line", "{reason} : {n}"),
    ("diagnostic.notify.sent", "Envoyées : {n}"),
    ("diagnostic.notify.suppressed", "Supprimées : {n}"),
    ("diagnostic.notify.title", "Notifications"),
    (
        "diagnostic.notify.unreadable",
        "Non mesuré : ces chiffres sont dans la base d'historique, qui n'a pas pu être lue",
    ),
    (
        "diagnostic.paused",
        "Activité et collecteur : figés, l'affichage est en pause.",
    ),
    (
        "diagnostic.read_at",
        "Matériel, capacités, base et notifications lus le {when}.",
    ),
    (
        "diagnostic.read_blocked",
        "Deux lectures ne se sont pas terminées. Relancez KernelPulse pour relire cet ordinateur.",
    ),
    (
        "diagnostic.read_failed",
        "La lecture n'a pas pu aller au bout. Réessayez.",
    ),
    (
        "diagnostic.read_none",
        "Matériel, capacités, base et notifications : non lus.",
    ),
    (
        "diagnostic.reading",
        "Lecture de cet ordinateur en cours\u{2026}",
    ),
    (
        "diagnostic.reason.access_denied",
        "Accès refusé par le système",
    ),
    (
        "diagnostic.reason.collector_not_running",
        "Le collecteur n'est pas lancé",
    ),
    (
        "diagnostic.reason.collector_other_version",
        "Un collecteur d'une autre version tourne : son état ne peut pas être lu",
    ),
    (
        "diagnostic.reason.collector_own_rights",
        "Mesuré par le collecteur, avec ses propres droits ; exhaustivité inconnue",
    ),
    (
        "diagnostic.reason.collector_refused",
        "Le programme qui répond n'est pas le collecteur attendu : il est refusé",
    ),
    (
        "diagnostic.reason.collector_state_pending",
        "L'état du collecteur n'est pas encore arrivé",
    ),
    (
        "diagnostic.reason.gpu_busy_percent",
        "Source : un seul chiffre du pilote graphique pour tout l'ordinateur, rien par programme",
    ),
    (
        "diagnostic.reason.gpu_drm_clients",
        "Source : le pilote graphique (DRM), programme par programme",
    ),
    (
        "diagnostic.reason.gpu_drm_clients_collector",
        "Source : le pilote graphique (DRM), pour les programmes que le collecteur peut lire",
    ),
    (
        "diagnostic.reason.gpu_drm_clients_own",
        "Source : le pilote graphique (DRM), pour vos programmes seulement",
    ),
    (
        "diagnostic.reason.gpu_engine_counters",
        "Source : compteurs des moteurs GPU de Windows",
    ),
    (
        "diagnostic.reason.gpu_no_counters",
        "Le pilote graphique ne publie aucun chiffre d'utilisation",
    ),
    (
        "diagnostic.reason.history_write_failed",
        "Le collecteur ne peut pas écrire l'historique",
    ),
    (
        "diagnostic.reason.needs_admin",
        "Nécessite les droits d'administrateur",
    ),
    (
        "diagnostic.reason.no_access_records",
        "Windows n'en garde pas la trace sur cet ordinateur",
    ),
    (
        "diagnostic.reason.no_device_detected",
        "Aucun appareil détecté",
    ),
    ("diagnostic.reason.no_gpu_detected", "Aucun GPU détecté"),
    (
        "diagnostic.reason.no_sensors_detected",
        "Aucun capteur détecté",
    ),
    (
        "diagnostic.reason.not_supported_on_os",
        "Non pris en charge sur ce système d'exploitation",
    ),
    (
        "diagnostic.reason.records_partly_refused",
        "Windows refuse de montrer une partie de ses relevés",
    ),
    (
        "diagnostic.reason.sensors_need_admin",
        "Si cet ordinateur a des capteurs de température, Windows ne les donne qu'aux administrateurs",
    ),
    (
        "diagnostic.reason.some_apps_unmatched",
        "Certaines applications intégrées à Windows ou du Store peuvent manquer",
    ),
    (
        "diagnostic.reason.through_sound_server",
        "Avec un serveur de son, c'est lui qui apparaît à la place du programme",
    ),
    (
        "diagnostic.reason.through_video_devices",
        "Vu par les périphériques vidéo ouverts, qui ne sont pas toujours des caméras ; les programmes des autres utilisateurs demandent les droits d'administrateur",
    ),
    ("diagnostic.reason.unknown", "Raison {key}"),
    ("diagnostic.refresh", "Relire"),
    (
        "diagnostic.report.title",
        "Rapport de diagnostic KernelPulse",
    ),
    ("diagnostic.title", "Diagnostic"),
    (
        "diagnostic.unread",
        "Non mesuré : cet ordinateur n'a pas pu être lu",
    ),
    (
        "diagnostic.warning.autostart_exe_missing",
        "Le programme de démarrage automatique est introuvable",
    ),
    (
        "diagnostic.warning.autostart_hash_changed",
        "Le programme de démarrage automatique a changé depuis l'installation",
    ),
    (
        "diagnostic.warning.autostart_record_missing",
        "Le programme de démarrage automatique ne peut pas être vérifié : son enregistrement est absent",
    ),
    (
        "diagnostic.warning.data_dir_exposed",
        "Le dossier de données est modifiable par d'autres utilisateurs",
    ),
    (
        "diagnostic.warning.unknown",
        "Avertissement inconnu ({key})",
    ),
];
