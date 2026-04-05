# Roadmap

Ce document fixe un ordre d'exécution réaliste pour construire Tape comme produit utilisable, pas comme projet de recherche.

Date de cette note : 4 avril 2026.

## État actuel

Phases déjà couvertes :
- phase 0 : vocabulaire, workspace, découpage des crates ;
- phase 1 : modèle métier, opérations, causalité minimale, merge ;
- phase 2 : store local `libsql` ;
- phase 3 : catalog node local ;
- phase 4 : import ;
- phase 5 : CLI de test/admin ;
- phase 6 : réplication entre appareils ;
- phase 7 : blobs et disponibilité locale ;
- phase 8 : premier player audible avec backend `rodio`, plus backend `dummy` pour les tests.
- phase 9.1 : bootstrap UI native minimale avec fenêtre, liste des morceaux et contrôle `play/pause`.
- phase 9.2 : réécriture de la UI desktop sur `GPUI`.

Phase courante :
- phase 9, UI et vraie orchestration applicative.
- sous-phase active : stabiliser la base `GPUI`, enrichir les surfaces et faire remonter davantage de logique vers `tape-app`.

## Schéma

```text
Appareil A                                      Appareil B
+-----------------------------------+           +-----------------------------------+
| tape                              |           | tape                              |
|                                   |           |                                   |
|  UI ----+                         |           |  UI ----+                         |
|         |                         |           |         |                         |
|  Player |----> tape-app <----+    |           |  Player |----> tape-app <----+    |
|         |                    |    |           |         |                    |    |
|  Catalog node -------------- +    |  <---->   |  Catalog node -------------- +    |
|         |                         | replication|         |                         |
|         v                         |           |         v                         |
|      tape-store                   |           |      tape-store                   |
+-----------------------------------+           +-----------------------------------+

Outil séparé de dev / test
+-----------------------------------+
| tape-catalog-cli                  |
|   -> tape-catalog                 |
|   -> tape-store                   |
|   -> tape-replication             |
+-----------------------------------+
```

## Lexique

- `tape`
  Le binaire final exécuté sur un appareil. Il embarque la UI, le player et le catalog node dans un seul process.

- `catalog`
  Le cœur métier de la bibliothèque musicale répliquée. Ce terme remplace `library`, trop ambigu en Rust.

- `catalog node`
  Une instance du moteur de catalogue embarquée dans l'application d'un appareil. Elle maintient l'état local, applique les opérations et participe à la réplication réseau.

- `player`
  Le composant temps réel chargé de la lecture audio locale.

- `UI`
  L'interface utilisateur. Elle n'appelle pas un serveur local ; elle parle directement à la couche applicative en mémoire.

- `replication`
  L'échange réseau entre catalog nodes de machines différentes.

- `store`
  La persistance locale. Elle stocke métadonnées, journal d'opérations, état de réplication et blobs audio.

- `tape-catalog-cli`
  Un outil séparé du binaire final. Il sert à tester le catalogue, le stockage et la réplication avant l'UI.

## Décision directrice

Tape doit être pensé dès le début comme un système répliqué multi-writer, même si chaque appareil exécute un unique binaire local.

Les décisions structurantes sont :
- un seul exécutable final par appareil ;
- aucune communication HTTP locale entre UI, player et catalog node ;
- la réplication ne concerne que les échanges entre appareils ;
- les changements synchronisés sont des opérations ;
- la convergence se décide par des règles de merge explicites selon le type de donnée ;
- l'outil CLI de test est un projet séparé du binaire final.

## Ce que la recherche montre

### 1. Ne pas commencer par un protocole pair-à-pair généraliste

- [Syncthing BEP](https://docs.syncthing.net/specs/bep-v1.html) est une excellente référence pour les idées de synchronisation de fichiers, mais il est trop large comme point de départ pour Tape.
- [CouchDB](https://docs.couchdb.org/en/stable/replication/conflicts.html) est utile comme référence de réplication et de conflits, mais le modèle de conflit sur document complet n'est pas suffisant pour les objets métier de Tape.

Conclusion :
- il faut garder les bonnes idées ;
- il ne faut pas adopter un protocole complet qui impose trop de structure trop tôt.

### 2. Le merge doit être pensé avant le transport

- [Automerge](https://automerge.org/) confirme l'intérêt d'un modèle orienté opérations et convergence.
- Son protocole de sync Rust suppose un flux fiable et ordonné entre pairs : [automerge::sync](https://docs.rs/automerge/latest/automerge/sync/index.html).

Conclusion :
- la vraie difficulté n'est pas seulement le transport ;
- la vraie difficulté est la sémantique de merge des données métier.

### 3. La séparation métadonnées / blobs est la bonne direction

- [iroh-docs](https://docs.rs/crate/iroh-docs/latest) montre un modèle où les métadonnées référencent des blobs adressés par hash.
- [iroh-blobs](https://docs.rs/iroh-blobs/latest/iroh_blobs/) est une piste utile pour plus tard pour le transfert de contenus.

Conclusion :
- il faut séparer la réplication des opérations métier du transfert de fichiers ;
- le protocole de blobs peut évoluer indépendamment du protocole métier.

### 4. Le stockage cible doit rester derrière une frontière claire

La préférence du projet est d'utiliser l'écosystème Turso plutôt que SQLite lui-même.

Source officielle :
- [docs.turso.tech/libsql](https://docs.turso.tech/libsql) indique que `libSQL` est un fork production-ready de SQLite, maintenu par Turso ;
- la même page indique aussi que `Turso Database` est une réécriture plus récente, recommandée pour les nouveaux projets, mais encore en évolution.

Conclusion :
- la couche `store` doit encapsuler proprement le backend ;
- le reste du projet ne doit pas dépendre directement d'une API SQL spécifique ;
- cela permet d'absorber les réalités de maturité de l'écosystème Turso sans re-dessiner toute l'architecture.

### 5. Les tests réseau doivent être déterministes

- [Turmoil](https://docs.rs/turmoil/latest/turmoil/) est adapté pour simuler partitions et reconnexions.
- [proptest-state-machine](https://docs.rs/proptest-state-machine/latest/proptest_state_machine/) convient bien aux séquences d'opérations concurrentes.
- [Stateright](https://docs.rs/stateright/latest/stateright/) reste une option si le protocole devient plus subtil.

Conclusion :
- la sync ne doit jamais être validée seulement par des tests manuels sur un vrai réseau.

## Modèle cible

### Modèle de processus

Sur chaque appareil :
- `tape` est un unique exécutable ;
- `UI`, `player`, `catalog node`, `replication` et `store` vivent dans le même process ;
- la communication interne se fait par appels directs et événements, pas par HTTP local.

À côté :
- `tape-catalog-cli` est un binaire séparé pour le développement, les tests manuels et l'administration.

### Modèle de réplication

- chaque appareil peut produire des opérations hors ligne ;
- chaque opération est identifiée ;
- le catalog node local les persiste dans son journal ;
- quand une connexion utile existe, les catalog nodes échangent leurs opérations et convergent.

La topologie exacte pourra varier :
- un appareil peut être configuré comme nœud central ;
- un appareil peut être configuré comme nœud enfant ;
- mais le modèle métier reste multi-writer.

### Modèle de merge à figer dès le début

#### Tags d'un morceau

Les tags ne doivent pas être remplacés en bloc. Ils doivent être représentés comme un ensemble répliqué.

Choix recommandé :
- OR-Set ou add-wins set.

Pourquoi :
- perdre silencieusement un tag ajouté hors ligne est pire qu'avoir à retirer un tag une seconde fois.

#### Compteurs d'écoute et temps d'écoute

Ces données ne doivent jamais être fusionnées par overwrite.

Choix recommandé :
- compteurs par `device_id`, puis agrégation par somme.

#### Champs éditables de métadonnées

Exemples :
- titre corrigé ;
- année ;
- numéro de piste ;
- couverture choisie manuellement.

Choix recommandé pour v1 :
- politique explicite champ par champ ;
- pas de merge implicite "magique".

#### État local non synchronisé

Exemples :
- fichier présent dans le cache local ;
- progression d'un téléchargement ;
- chemin local ;
- périphérique de sortie audio.

Ces données ne doivent pas entrer dans la convergence globale.

#### Opérations métier à prévoir tôt

- `add_tag_to_track`
- `remove_tag_from_track`
- `rename_tag`
- `merge_tags`
- `record_listen`
- `record_listening_time`
- `update_track_metadata`
- `set_cover_art`

## Stratégie de test

### Niveaux de test

1. Tests unitaires
   - types métier ;
   - règles de merge ;
   - identifiants et causalité ;
   - opérations et validation.

2. Tests d'intégration de stockage
   - persistance locale ;
   - migrations ;
   - journal d'opérations ;
   - matérialisation de l'état courant.

3. Tests d'intégration du catalogue
   - import ;
   - recherche ;
   - filtrage par tags ;
   - édition locale ;
   - projection de l'état matérialisé.

4. Tests de machine à états
   - séquences d'opérations concurrentes ;
   - replays ;
   - idempotence ;
   - convergence.

5. Tests réseau déterministes
   - partitions ;
   - latence ;
   - reconnexion ;
   - doublons ;
   - réordonnancement raisonnable.

### Invariants à vérifier

- aucun tag synchronisé ne disparaît silencieusement à cause d'un overwrite ;
- deux écoutes concurrentes sur deux appareils augmentent toutes deux le compteur agrégé ;
- une opération rejouée avec le même `op_id` n'est pas appliquée deux fois ;
- après reconnexion et stabilisation du réseau, tous les appareils convergent ;
- une édition manuelle n'est pas silencieusement écrasée par un enrichissement automatique ;
- un téléchargement interrompu ne produit jamais un fichier final corrompu ;
- un blob partiel n'est jamais présenté comme disponible à la lecture.

## Tâches ordonnées

### Phase 0. Poser le vocabulaire et le squelette

Objectif :
- figer les mots ;
- figer les frontières ;
- créer le workspace ;
- documenter le rôle de chaque crate pour les futurs agents.

À faire :
- introduire le terme `catalog` ;
- introduire le schéma de process unique ;
- créer les crates et binaires ;
- documenter but et interfaces de chaque membre du workspace.

### Phase 1. Modèle métier et merge

Objectif :
- figer la sémantique avant l'implémentation concrète.

À faire :
- définir `Track`, `Album`, `Artist`, `Tag`, `DeviceId`, `NodeId`, `BlobId`, `TrackSource` ;
- définir `Operation`, `OpId`, la causalité minimale et les métadonnées de réplication ;
- définir les politiques de merge par type de donnée ;
- définir ce qui est synchronisé et ce qui reste local ;
- définir les projections matérialisées nécessaires à la UI et au player.

Tests :
- convergence des tags ;
- agrégation des compteurs ;
- validation des opérations ;
- sérialisation des types fondamentaux.

### Phase 2. Store local

Objectif :
- avoir une persistance locale claire et remplaçable.

À faire :
- créer la frontière `store` ;
- persister journal d'opérations, état matérialisé, état de réplication, blobs et cache local ;
- viser l'écosystème Turso derrière cette frontière ;
- garder l'API de stockage indépendante des choix fins du backend.

Tests :
- migrations ;
- idempotence d'application des opérations ;
- reconstruction de l'état depuis le journal ;
- cohérence entre journal et vues matérialisées.

### Phase 3. Catalog node local

Objectif :
- rendre le moteur local utilisable sans réseau.

À faire :
- appliquer les opérations au catalogue ;
- exposer recherche, filtrage, lecture et navigation ;
- gérer les tags ;
- produire les vues utiles au player ;
- accumuler les opérations hors ligne.

Tests :
- scénarios d'édition locale ;
- requêtes de recherche ;
- projections par tags ;
- reconstruction après redémarrage.

### Phase 4. Import

Objectif :
- remplir le catalogue depuis des dossiers musicaux.

À faire :
- scan récursif ;
- lecture des métadonnées audio ;
- identification de contenu ;
- détection de doublons ;
- création d'opérations d'import ou d'ingestion.

Tests :
- corpus de test ;
- doublons ;
- métadonnées manquantes ;
- déplacements et renommages locaux.

### Phase 5. `tape-catalog-cli`

Objectif :
- avoir un outil de test et d'admin avant la UI.

À faire :
- `import`
- `search`
- `show track`
- `tag add`
- `tag remove`
- `tag rename`
- `show ops`
- `sync status`

Tests :
- snapshots CLI ;
- scénarios bout en bout locaux ;
- scénarios simples de réplication.

### Phase 6. Réplication entre appareils

Objectif :
- faire converger plusieurs catalog nodes.

À faire :
- échange d'identité des appareils ;
- échange d'opérations ;
- accusés de réception ;
- déduplication par `op_id` ;
- persistance de la causalité minimale ;
- rattrapage après coupure réseau.

Tests :
- `turmoil` ;
- `proptest-state-machine` ;
- convergence après partitions et reconnexions.

### Phase 7. Blobs et disponibilité locale

Objectif :
- synchroniser la disponibilité des fichiers sans coupler cela au merge métier.

À faire :
- politique de téléchargement locale ;
- file d'attente de transferts ;
- reprise après interruption ;
- vérification d'intégrité ;
- commit atomique des fichiers téléchargés.

Tests :
- coupure en plein transfert ;
- reprise ;
- détection de blob invalide ;
- absence de faux positifs "jouable localement".

### Phase 8. Player

Objectif :
- lire rapidement un morceau disponible localement.

À faire :
- résolution de `TrackSource` ;
- lecture ;
- pause ;
- seek ;
- skip ;
- émission d'événements de lecture ;
- production d'opérations `record_listen` et `record_listening_time`.

Tests :
- transitions de lecture ;
- erreurs d'ouverture ;
- intégration avec le catalogue.

État :
- phase couverte ;
- le player sait déjà lire localement une piste importée ;
- le backend actuel est volontairement simple (`rodio`) ;
- la suite consiste à améliorer la qualité de l'architecture audio, pas à découvrir la lecture.

### Phase 9. UI

Objectif :
- brancher une vraie UI sur des couches déjà stables, puis la raffiner.

À faire :
- navigation du catalogue ;
- recherche ;
- filtres par tags ;
- contrôle de lecture ;
- visibilité de l'état de sync ;
- visibilité de la disponibilité locale.

État :
- partiellement couvert ;
- le binaire `tape` ouvre une vraie fenêtre native basée sur `GPUI` ;
- la UI liste les morceaux, permet la sélection et pilote `play/pause` ;
- la UI expose déjà header de contenu, modal de recherche, panneau tags placeholder et panneau tracklist réel ;
- `tape-app` ouvre le store local et orchestre déjà le catalogue et le player ;
- il manque encore l'import local, les tags, les vues de sync/download et une couche applicative plus riche entre UI et services.

Stabilisation immédiate :
- corriger le scroll de la vue principale de données ;
- empêcher les panneaux latéraux de se contracter à des largeurs absurdes ;
- faire rétrécir la vue centrale au lieu de la décaler hors écran ;
- remplacer les libellés texte des contrôles player par de vraies icônes ;
- afficher la pochette quand un `cover_art` local est disponible, avec fallback propre sinon ;
- permettre le seek à la souris sur la barre de progression.

État après stabilisation immédiate :
- la barre de progression est maintenant scrubable à la souris ;
- le `seek` n'est envoyé qu'au relâchement ;
- le polling player a été réduit à `500ms` et déplacé dans `tape-app`.
- la tracklist est maintenant portée par `tape-app`, dérivée depuis la vue courante au clic, et affichée dans le panneau dédié.
- sa projection UI est maintenant limitée à une fenêtre de `64` entrées à partir du morceau courant, au lieu d'envoyer toute la file.
- le recentrage sur le morceau courant se fait maintenant à l'ouverture du panneau seulement, pas à chaque changement de lecture.

Dette technique UI maintenant identifiée :
- `tape-ui/src/lib.rs` est encore trop monolithique ;
- la UI fait encore un peu de coordination locale de surface, mais la projection principale vit maintenant dans `tape-app` ;
- le polling du player a été remonté dans `tape-app`, ce qui retire le blocage côté UI, mais il faut encore des subscriptions plus ciblées ;
- le modal de recherche utilise encore un input texte maison ;
- la track list n'est pas virtualisée ;
- la tracklist dérive encore d'une référence de vue limitée (`track_id`, recherche, groupement, tri) et devra intégrer les futurs filtres tags ;
- les icônes passent maintenant par un vrai `AssetSource` GPUI, mais l'app doit encore être redémarrée pour reprendre des changements de SVG ;
- les constantes de layout/couleurs ne sont pas encore centralisées dans un thème.

Travail de maintenabilité prioritaire :
- découper `tape-ui` en sous-modules : `window_header`, `player_bar`, `library`, `search_modal` ;
- continuer le découpage de `tape-app` en commandes/queries/view models par surface ;
- remplacer le polling générique restant par des flux d'événements ou snapshots abonnables ;
- ajouter des tests ciblés sur le tri, la sélection, la recherche et les actions player ;
- isoler styles, tailles et icônes dans une couche plus stable.

Tests :
- tests d'intégration des flux critiques ;
- le cœur de la fiabilité reste garanti par les couches inférieures.

### Phase 10. Enrichissement de métadonnées

Objectif :
- améliorer progressivement la qualité de la bibliothèque.

À faire :
- couverture ;
- corrections de tags ;
- dates et champs manquants ;
- distinction claire entre enrichissement automatique et édition manuelle.

Tests :
- provenance des changements ;
- non-régression ;
- non-écrasement des éditions manuelles.

## Ce qu'il faut éviter

- modéliser les mises à jour concurrentes comme des remplacements d'objets complets ;
- introduire HTTP entre composants locaux ;
- laisser la UI définir le modèle métier ;
- faire fuiter les détails du backend Turso hors de `tape-store` ;
- mélanger protocole de réplication métier et protocole de transfert de blobs ;
- introduire GPUI avant d'avoir validé le catalogue et la réplication par le CLI.
