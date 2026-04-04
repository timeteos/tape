# tape-protocol

## But

Contrat de messages échangés entre catalog nodes.

## Possède

- messages de handshake ;
- push / ack d'opérations ;
- pull d'opérations manquantes ;
- téléchargement simple de blob par identifiant ;
- enveloppes sérialisables de requête / réponse.

## Interfaces publiques

- types sérialisables dédiés au réseau

## Ne doit pas faire

- logique de merge ;
- persistance ;
- orchestration de haut niveau.
