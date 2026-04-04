# tape-protocol

## But

Contrat de messages échangés entre catalog nodes.

## Possède

- messages de handshake ;
- push / ack d'opérations ;
- futurs messages de sync et de transfert.

## Interfaces publiques

- types sérialisables dédiés au réseau

## Ne doit pas faire

- logique de merge ;
- persistance ;
- orchestration de haut niveau.

