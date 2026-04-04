# `tape-import`

But :
- scanner des fichiers audio locaux ;
- extraire les métadonnées utiles ;
- identifier le contenu par hash stable ;
- injecter de nouvelles pistes dans le `catalog` ;
- mettre à jour l'état local des blobs pour les fichiers présents sur l'appareil.

Interfaces :
- `import_path(&CatalogEngine<_>, path)` pour lancer un import récursif sur un fichier ou dossier ;
- `ImportSummary` pour inspecter ce qui a été importé, rafraîchi, ignoré, dupliqué ou en erreur ;
- `ImportItemOutcome` pour comprendre le sort de chaque fichier audio reconnu.

Contraintes :
- le chemin local reste dans `tape-store` via `BlobCacheEntry` ;
- l'identité de contenu repose sur `BlobId` et `TrackId` dérivés du hash BLAKE3 ;
- les fichiers non audio sont ignorés explicitement plutôt que traités comme des erreurs.
