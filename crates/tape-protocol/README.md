# tape-protocol

## But

Contrat de messages échangés entre catalog nodes.

Le protocole doit rester volontairement petit, versionnable et découplé des structures internes du player, de la UI et du store.

## Possède

- messages de handshake ;
- push / ack d'opérations ;
- pull d'opérations manquantes ;
- téléchargement simple de blob par identifiant ;
- téléchargement de pochette par identifiant de piste ;
- transfert direct de base `.db` pour le bootstrap initial ;
- enveloppes sérialisables de requête / réponse.

État actuel :
- ce protocole couvre la sync métier, le fetch simple de blobs, le fetch de pochette par piste et le transfert de base complète ;
- il ne couvre toujours pas le réveil temps réel entre pairs.

## Interfaces publiques

- types sérialisables dédiés au réseau

Découpage conceptuel visé :
- `sync` pour la causalité et le journal métier ;
- `blob` pour les requêtes de téléchargement de blobs audio et artwork ;
- `bootstrap` pour le transfert initial de base complète ;
- `hello` / identité de pair ;
- versionnement explicite dès que le protocole cesse d'être expérimental.

Leçons utiles du repo d'inspiration :
- garder les messages réseau petits et spécialisés ;
- ne pas laisser remonter dans le protocole des structures UI ou player ;
- isoler plus tard les messages de réveil/abonnement des messages de rattrapage réel.

## Ne doit pas faire

- logique de merge ;
- persistance ;
- orchestration de haut niveau.
