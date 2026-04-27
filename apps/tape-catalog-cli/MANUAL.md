# Manuel `tape-catalog-cli`

Ce manuel décrit l'usage courant du CLI pour tester le catalogue, l'import et la réplication avant l'UI.

## Principes

- chaque catalogue local vit dans une base `libsql` pointée par `--db` ;
- chaque appareil doit avoir un `--device-id` stable ;
- chaque nœud de réplication doit avoir un `--node-id` stable ;
- les blobs téléchargés localement sont stockés dans `--blob-dir`, ou par défaut dans un dossier dérivé de `--db` ;
- `sync run` fait une sync bidirectionnelle en une seule commande ;
- `sync watch` refait cette sync périodiquement, mais ce n'est pas un push-notify temps réel ;
- `download tagged` télécharge localement les blobs des pistes marquées par un tag donné.

## Commandes principales

```bash
tape-catalog-cli --db <path> --device-id <device> --node-id <node> import <path>
tape-catalog-cli --db <path> --device-id <device> --node-id <node> search <query>
tape-catalog-cli --db <path> --device-id <device> --node-id <node> show track <track_id>
tape-catalog-cli --db <path> --device-id <device> --node-id <node> show ops
tape-catalog-cli --db <path> --device-id <device> --node-id <node> tag add <track_id> <tag_id> [--name <name>]
tape-catalog-cli --db <path> --device-id <device> --node-id <node> tag remove <track_id> <tag_id>
tape-catalog-cli --db <path> --device-id <device> --node-id <node> tag rename <tag_id> <new_name>
tape-catalog-cli --db <path> --device-id <device> --node-id <node> player resolve <track_id>
tape-catalog-cli --db <path> --device-id <device> --node-id <node> player script <track_id> --steps <script>
tape-catalog-cli --db <path> --blob-dir <path> --device-id <device> --node-id <node> download tagged --peer <addr> --tag <tag_id>
tape-catalog-cli --db <path> --device-id <device> --node-id <node> sync status
tape-catalog-cli --db <path> --device-id <device> --node-id <node> sync serve --listen <addr>
tape-catalog-cli --db <path> --device-id <device> --node-id <node> sync run --peer <addr>
tape-catalog-cli --db <path> --device-id <device> --node-id <node> sync watch --peer <addr> [--interval-secs <n>]
```

## Workflow local simple

Créer un catalogue local et importer des fichiers :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  --device-id desktop-a \
  --node-id node-a \
  import testdata/simple_track
```

Chercher un morceau :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  --device-id desktop-a \
  --node-id node-a \
  search Björk
```

Afficher une piste :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  --device-id desktop-a \
  --node-id node-a \
  show track track:<blob-hash>
```

Résoudre la source de lecture locale d'une piste :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  --device-id desktop-a \
  --node-id node-a \
  player resolve track:<blob-hash>
```

Jouer un petit scénario local de player sans UI :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  --device-id desktop-a \
  --node-id node-a \
  player script track:<blob-hash> --steps "play,sleep:1500,pause,status"
```

Script disponible :
- `play`
- `pause`
- `seek:<millisecondes>`
- `sleep:<millisecondes>`
- `skip`
- `stop`
- `status`

Ce mode sert à tester la session de playback et l'intégration avec le catalogue.
Limite actuelle :
- il produit maintenant un vrai son via le backend audio local par défaut ;
- il reste centré sur une seule piste ou une petite queue ;
- il n'expose pas encore les contrôles système ni une interface interactive continue.

Pour forcer le backend muet, utile en CI ou sur une machine sans sortie audio :

```bash
TAPE_PLAYBACK_BACKEND=dummy cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  player script track:<blob-hash> --steps "play,sleep:1000,pause,status"
```

## Workflow de réplication à deux nœuds

Terminal 1, nœud A :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  --device-id desktop-a \
  --node-id node-a \
  sync serve --listen 127.0.0.1:4101
```

Terminal 2, nœud B :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/b.db \
  --device-id laptop-b \
  --node-id node-b \
  sync serve --listen 127.0.0.1:4102
```

Importer sur A :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  --device-id desktop-a \
  --node-id node-a \
  import testdata/simple_track
```

Puis lancer une sync depuis B vers A :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/b.db \
  --device-id laptop-b \
  --node-id node-b \
  sync run --peer 127.0.0.1:4101
```

Cette commande :
- pousse les opérations locales de B vers A ;
- récupère les opérations qu'il manque à B ;
- met à jour l'état de pair dans `sync status`.

Vérifier sur B :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/b.db \
  --device-id laptop-b \
  --node-id node-b \
  search Hyper-Ballad
```

Télécharger ensuite les pistes marquées `tag-to-download` depuis A :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/b.db \
  --blob-dir .tape/b.blobs \
  --device-id laptop-b \
  --node-id node-b \
  download tagged --peer 127.0.0.1:4101 --tag tag-to-download
```

Cette commande :
- liste les pistes portant le tag demandé ;
- saute celles déjà présentes localement ;
- récupère les blobs manquants depuis le pair ;
- vérifie leur hash BLAKE3 ;
- les écrit localement de façon atomique ;
- met à jour le cache local des blobs dans la base de catalogue.

## Sync continue simple

Pour un comportement plus proche d'une propagation continue, utiliser :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/b.db \
  --device-id laptop-b \
  --node-id node-b \
  sync watch --peer 127.0.0.1:4101 --interval-secs 2
```

Limite actuelle :
- `sync watch` est un polling périodique ;
- il n'y a pas encore de mécanisme de notification push temps réel entre nœuds.

## Inspection et debug

Afficher le journal d'opérations :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  --device-id desktop-a \
  --node-id node-a \
  show ops
```

Afficher l'état de réplication connu :

```bash
cargo run -p tape-catalog-cli -- \
  --db .tape/a.db \
  --device-id desktop-a \
  --node-id node-a \
  sync status
```

## Limites de cette phase

- pas encore de tests réseau déterministes `turmoil` ;
- pas encore de découverte automatique de pairs ;
- le transfert de blobs existe, mais avec un protocole TCP JSON très simple ;
- pas encore de notifications temps réel ;
- pas encore de politique avancée de file d'attente, reprise ou priorisation des téléchargements.
