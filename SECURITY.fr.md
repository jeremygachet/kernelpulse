# Politique de sécurité

## Signaler une vulnérabilité

N'ouvrez pas de ticket public pour un problème de sécurité. Utilisez le canal de signalement privé du dépôt : sur <https://github.com/jeremygachet/kernelpulse>, ouvrez l'onglet **Security** puis choisissez **Report a vulnerability**.

Indiquez la version, le système d'exploitation, les étapes pour reproduire et l'impact observé. N'incluez ni secret réel ni donnée personnelle dans le signalement.

## Versions prises en charge

Seule la dernière version publiée est prise en charge. Les correctifs sont livrés dans une nouvelle version ; les versions plus anciennes ne sont pas corrigées.

## Délai de réponse

Ce projet libre est personnel. L'objectif est un accusé de réception sous 7 jours et une première évaluation sous 30 jours. Le correctif est publié dès qu'il est prêt ; le signalement est alors divulgué avec lui.

## Périmètre

KernelPulse est un moniteur de processus léger. Ce n'est **pas** un antivirus, un système de détection d'intrusion ni un produit de sécurité : il ne détecte ni ne bloque les logiciels malveillants, et ses appréciations sur un processus sont des informations, pas une garantie.

Dans le périmètre : les vulnérabilités de KernelPulse lui-même, par exemple la gestion des clés d'API stockées, la communication locale entre l'interface et le collecteur, les artefacts de publication ou les données envoyées aux fournisseurs d'IA.

Hors périmètre : les faiblesses du système d'exploitation, des services d'IA tiers, ou d'une machine déjà compromise.

## Remerciements

Les personnes qui aident à améliorer la sécurité de KernelPulse sont remerciées dans les notes de version, sauf si elles préfèrent rester anonymes.
