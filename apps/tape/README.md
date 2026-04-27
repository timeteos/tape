# tape

## But

Binaire final exécuté sur un appareil.

Il assemble dans un seul process :
- la UI ;
- le player ;
- le catalog node ;
- la réplication ;
- le stockage local.

Le repo d'inspiration confirme qu'un binaire final propre doit faire peu de choses lui-même :
- initialiser le runtime ;
- initialiser les providers et services ;
- construire l'app ;
- lancer la UI.

## Interfaces

- entrée utilisateur finale ;
- point de boot du produit ;
- aucune API réseau locale.

Responsabilités concrètes visées :
- initialiser le runtime async ;
- ouvrir le catalogue local ;
- construire `tape-app` ;
- brancher `tape-ui` ;
- démarrer les tâches locales nécessaires sans exposer de protocole local entre composants.

État actuel :
- cette crate parse maintenant les arguments `--db` et `--device-id` ;
- elle choisit une base locale par défaut dans le dossier de données utilisateur ;
- elle ouvre `AppShell` puis lance la vraie fenêtre native fournie par `tape-ui` sur `GPUI` ;
- elle délègue entièrement import, playback, pairing, réplication et téléchargements aux crates `tape-app` / `tape-ui`.

Point de vigilance actuel :
- le binaire reste simple comme prévu ;
- la vraie dette UI/applicative n'est pas ici, mais dans le découpage encore trop monolithique de `tape-ui` et du contrôleur central de `tape-app`.

Utilisation actuelle :

```bash
cargo run -p tape -- --db /chemin/vers/catalog.db
```

Si `--db` est omis, l'application utilise un chemin par défaut dans le dossier de données local de l'utilisateur.

## Dépendances

- `tape-app`
- `tape-ui`
