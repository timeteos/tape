# tape-catalog

## But

Moteur métier du catalogue musical répliqué.

## Possède

- application des opérations ;
- matérialisation de l'état courant ;
- requêtes de recherche et de navigation ;
- logique de tags et de merge.

## Interfaces publiques

- `CatalogEngine`
- API async orientée opérations et requêtes
- dépend d'un `CatalogStore` pour la persistance

## Dépendances

- `tape-core`
- `tape-store`

## Ne doit pas faire

- transport réseau ;
- rendu UI ;
- sortie audio.
