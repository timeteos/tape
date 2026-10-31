# tape-net-legacy

> **Legacy crate (formerly `tape-replication`).** It is being split into
> `discovery`, `transfer` and `network`, and its metadata sync is replaced by the
> standalone `tape-replication` protocol crate; it is deleted once empty. See
> [ADR 0001](../../../docs/decisions/0001-sql-tables-are-the-read-model.md) and
> [ADR 0002](../../../docs/decisions/0002-crate-layout.md).

## But

Gérer la réplication entre appareils.

Cette crate orchestre le transport et les échanges, mais ne décide pas de la sémantique métier. Le merge reste dans `tape-core` / `tape-catalog`.

## Possède

- transport réseau entre catalog nodes ;
- handshake `hello` ;
- `push` / `pull` bidirectionnels ;
- téléchargement de blob à la demande ;
- téléchargement de pochette par piste, en lisant un blob de pochette déjà connu ou en extrayant artwork embarqué/sidecar depuis le fichier audio local du pair ;
- déduplication par `op_id` et rattrapage ;
- persistance de l'état de pair dans `tape-catalog` ;
- serveur TCP JSON simple pour la phase 6 ;
- découverte LAN via mDNS/DNS-SD pour les apps Tape qui acceptent un nouveau device ;
- endpoint de pairing TCP court-vivant avec clé locale sur 6 caractères ;
- transfert du fichier .db complet pour le bootstrap initial d'un nouvel appareil (FetchDatabase) ;

Le protocole actuel est volontairement conservateur :
- journal d'opérations comme source de vérité ;
- transport requête/réponse simple ;
- téléchargement explicite des blobs ;
- bootstrap initial par transfert du fichier `.db`, puis ingestion côté catalogue ;
- pas encore de `pub/sub` ni de réveil temps réel.

## Interfaces publiques

- `ReplicationTransport`
- `ReplicationManager`
- `Discovery`
- `DiscoveryEvent`
- `DiscoveredPeer`
- `PairingCode`
- `PairingSession`
- `Replicator`
- `TcpJsonTransport`
- `serve_tcp_listener`
- `ReplicationManager::fetch_database` — télécharge le fichier .db du pair distant vers un chemin local avec callback de progression (bytes reçus / total)
- `ReplicationManager::download_tracks` — télécharge les blobs audio de pistes explicites depuis un pair pairé
- `ReplicationManager::download_blobs` — télécharge une liste de blobs explicites
- `ReplicationManager::download_track_artwork` — télécharge ou extrait les pochettes d'une liste de pistes
- `TcpJsonTransport::fetch_database` — implémentation bas niveau du transfert : envoi d'une requête `FetchDatabase`, réception d'un header JSON avec la taille, puis streaming des bytes bruts du fichier

`ReplicationManager` est la frontière attendue par `tape-app` pour la découverte, le pairing, le probing, la sync metadata, le bootstrap `.db`, les téléchargements explicites et les pochettes. La découverte mDNS, le pairing TCP, le probing, le transfert `.db`, les téléchargements de pistes depuis un pair et le téléchargement/extraction d'artwork sont câblés. Les commandes génériques "sync/download depuis n'importe quel peer" restent incomplètes côté `tape-app`, même si les primitives bas niveau existent ici.

Découpage interne visé :
- `handshake`
- `sync`
- `blob_transfer`
- `peer_state`
- `discovery`
- `pairing`
- `wakeup`

Le repo d'inspiration rappelle aussi qu'il faut distinguer clairement les contrôleurs système locaux de la vraie réplication réseau. Ici, seule la communication inter-appareils doit vivre.

TODO :
- ajouter un mécanisme de réveil léger entre pairs pour éviter le polling permanent ;
- ajouter une vraie file de téléchargement locale avec reprise, priorités et état détaillé ;
- tester la convergence et les partitions avec `turmoil`.
- remplacer le serveur TCP JSON actuel par un transport mieux cadré quand le protocole se stabilisera.
- ajouter des requêtes de téléchargement plus haut niveau au `BlobTransferService` quand l'UI aura besoin de télécharger une sélection calculée par tag.

État actuel :
- la réplication des opérations fonctionne ;
- le téléchargement explicite de blobs fonctionne ;
- `ReplicationManager::discover_peers` browse le service mDNS `_tape._tcp.local.` ;
- `ReplicationManager::start_pairing_server` génère une clé, expose un endpoint TCP local et annonce le service via mDNS ;
- `ReplicationManager::submit_pairing_code` envoie la clé au peer découvert et reçoit l'identité du peer si elle est acceptée ;
- le setup initial d'un nouvel appareil passe maintenant par un transfert direct du fichier .db du pair source, sans échange d'opérations ; le protocole envoie un header JSON avec la taille puis stream les bytes bruts du fichier ;
- après pairing, le manager télécharge le .db du pair source et l'ingère dans le catalogue local via tape-catalog::ingest_database ;
- le manager sait télécharger les blobs audio de pistes explicites et les pochettes manquantes ;
- `sync watch` reste basé sur polling.

## Dépendances

- `tape-core`
- `tape-protocol`

## Ne doit pas faire

- servir d'API locale entre UI et catalogue ;
- contenir le modèle métier principal.
