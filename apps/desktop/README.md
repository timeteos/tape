# apps/desktop

## But

Adapter la couche applicative vers une interface utilisateur desktop réelle.

La UI desktop actuelle repose maintenant sur `GPUI`, conformément au découpage visé dans le README et la roadmap. Le package contient aussi le petit bootstrap binaire qui instancie `TapeApp`.

Le repo d'inspiration montre qu'une UI de lecteur de musique finit vite avec beaucoup de surface :
- bibliothèque ;
- recherche ;
- queue ;
- paramètres ;
- disponibilité locale ;
- contrôles de lecture ;
- command palette ;
- écrans de debug.

Le rôle de l'adaptateur desktop n'est pas d'inventer le métier, mais d'organiser ces surfaces.

## Possède

- vues ;
- wiring UI ;
- traduction des actions utilisateur en commandes applicatives.
- sélection locale courante ;
- affichage de l'état du player.

## Interfaces publiques

- point d'entrée UI ;
- helpers de boot temporaires.

Interface actuelle concrète :
- `run(app)`

Lancement depuis la racine :
- `cargo run tape`
- `cargo run tape --db ./device.db` (each device database is its own device: two `--db` give two devices on one machine)
- `cargo run tape --offline` (pas de synchronisation avec les autres appareils ; il n'y a pas d'option de port : le réseau demande son port à l'OS)

### Windows

Avec Visual Studio Build Tools et le SDK Windows installés, compiler depuis
PowerShell. Si `fxc.exe` est absent du `PATH`, indiquer son chemin à GPUI.

```powershell
$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
cargo build --release --locked -p tape
```

Par défaut, Tape utilise `%LOCALAPPDATA%\tape\device.db` et garde le dossier
`files` à côté. `--db` permet d'ouvrir une autre base, avec un dossier de
fichiers voisin. Les commandes média Windows suivent la lecture de Tape via
les contrôles multimédias système (SMTC).

Un build de développement lit les ressources dans le dossier `assets` du dépôt.
Le binaire Windows compilé avec `--release` embarque ses icônes et ses polices.
Pour préparer l’exécutable de distribution et le paquet du Microsoft Store,
lancer `./ci/windows.ps1` depuis la racine du dépôt.

Une version publiée de Tape x64 recherche les mises à jour au démarrage,
télécharge le binaire et vérifie le manifeste signé ainsi que son empreinte
SHA-512. Le remplacement de l’exécutable se fait après la fermeture de Tape.
Le bouton de redémarrage rouvre Tape avec les mêmes arguments. Les bibliothèques
restent dans le dossier de données de l’appareil.

Le paquet MSIX du Microsoft Store contient le même `tape.exe`. Lancé depuis ce
paquet, Tape le détecte : il laisse le Store faire les mises à jour et envoie
ses notifications sous l’identité du paquet. Le manifeste
(`windows/AppxManifest.xml`) désactive la virtualisation des écritures dans
AppData, si bien que les deux installations partagent `%LOCALAPPDATA%\tape`
et qu’une désinstallation depuis le Store garde la bibliothèque. Les logos de
`windows/Assets` sont produits par `assets/brand/generate.mjs`.

## Dépendances

- `tape-app`, `tape-core`, `tape-import-export`, `tape-network`, `tape-notifications`, `tape-player`

## How the UI code is written

Read this before changing the UI. `tests/conventions.rs` checks the rules a
compiler cannot.

Where things are:
- `src/main.rs`: arguments, `TapeApp` assembled with its services;
  `src/lib.rs`: window, actions, key bindings.
- `src/root.rs`, `src/root/*.rs`: `TapeRoot`, the view that holds the state.
  It holds the view models of `tape-app` (one field each, replaced whole by
  `root/subscriptions.rs`) and the state that is the UI's alone: selection,
  scroll positions, overlays. It draws the overlays and lays out the
  window's regions, each drawn by a thin cached view (`root/surfaces.rs`:
  sidebar, header and player bar, catalog with the side panel, tracklist)
  that renders `TapeRoot`'s `render_*` of its region. GPUI draws a cached
  view again only when it is notified or its bounds change: `cx.notify()`
  on the root draws every region again, so a state change is never missed;
  what changes often (scroll, hover, rail, resize drags, the player's
  clock) notifies only its region, with `self.surfaces.notify(Surface::…)`
  or `self.surfaces.id(…)` as a `notify_id`.
- `src/components/<surface>.rs`: one surface per file, as
  `impl TapeRoot { fn render_<surface>(&self, cx) -> AnyElement }` and its
  handlers.
- `src/components/ui.rs`: the presentational pieces (buttons, `icon`,
  `h_flex`/`v_flex`, dialog `card`, `modal_layer`, badges). No app state.
- `src/theme.rs`: every colour and reused size.

Rules:
1. Data and business rules belong to `tape-app`. The UI shows view models
   and sends commands with `self.dispatch(AppCommand::…)`. A UI that has to
   compute something from several rows is missing a view-model field.
2. Build from `ui.rs`: a button, dialog card, backdrop or icon is never
   rebuilt from `div()` in a component. Add a piece to `ui.rs` when a second
   place needs it, not before.
3. Colours come from `theme()`; a new colour is a new token in `theme.rs`.
4. A modal or menu is a variant of `Overlay` (`root/overlays.rs`), drawn by
   `render_overlay`, its state inside the variant; never a flag on
   `TapeRoot`. The stack gives Escape and focus.
5. A new view model: one `self.watch(…)` in `root/subscriptions.rs` and its
   reset in `apply_state_snapshot`.
6. An answer to an async request applies only if `ui_generation` has not
   changed since it was asked.
7. A track row goes through `track_row_behaviour` (selection, playback,
   menu, drag); clicks on a track are not wired again elsewhere.
8. Less code: reuse before adding, delete what is no longer used (no
   `allow(dead_code)`), split a file that passes 1,000 lines by surface.
9. Before finishing: `cargo fmt`, `cargo clippy -p tape --all-targets -- -D
   warnings`, `cargo test -p tape`, each with its own `CARGO_TARGET_DIR`.

État actuel :
- cette crate ouvre une fenêtre native `GPUI` ;
- `TapeApp::open` rend la main tout de suite : la fenêtre affiche « Opening… » tant que l'état est `Loading` ;
- elle consomme des subscriptions séparées par surface (`player`, `catalog`, `tracklist`, `search_palette`, `tags`, `track_tags`, `status`, `library_info`, `listening_stats`, `ranking`, `downloads`) au lieu d'un snapshot applicatif unique ;

Les pages Listening et Ranking de Settings (cadre commun des fenêtres à barre
latérale : `src/components/sidebar_modal.rs`) portent sur toute la bibliothèque.
Listening (`src/components/listening_stats.rs`) affiche les statistiques de toute
la bibliothèque sur les 7, 30 ou 365 derniers jours ou depuis la première écoute
(contrôle segmenté : 7 et 30 jours toujours, 1 an une fois que des écoutes
remontent à plus de 30 jours, depuis le début à plus d'un an ; une durée non
proposée s'affiche comme la plus longue proposée), à la manière d'un rapport ggplot2 : un
encadré d'information (définition d'une écoute), les chiffres clés, le temps
d'écoute en aire lissée (monotone, par jour, semaine ou mois selon la durée)
sur une grille, puis les classements, un par ligne, en barres horizontales avec axe et
valeurs ; un nom coupé s'affiche entier au survol, par-dessus les barres
(`src/components/reveal_text.rs`, comme une cellule de la liste des pistes). `Export CSV` enregistre les écoutes de la durée choisie
(`TapeApp::listens_csv`). La durée choisie reste en mémoire pendant
l'exécution ; les données sont relues à l'ouverture et au changement de durée,
sans rafraîchissement continu.
Ranking (`src/components/ranking.rs`) montre un duel entre deux pistes : un clic
sur une carte (pochette, titre, artiste, note Elo) la préfère, `Can't decide`
compte un match nul. Le bouton rond sur la pochette d'une piste présente sur
l'appareil l'écoute sans toucher à la tracklist (`PreviewDuelTrack`) : la
lecture principale se met en pause, l'autre piste aussi et garde sa position,
affichée sous la carte avec la durée ; un clic sur cette barre l'écoute
depuis cet endroit. Le duel et le classement forment une liste (`ListState`)
qui ne dessine que les lignes visibles. Au clavier : ← et → choisissent, ↓ fait
match nul, Espace écoute la piste de gauche puis passe à l'autre. Quitter la
page ou Settings arrête l'écoute (`StopDuelPreview`).
Dessous, le classement des 100 meilleures pistes par note Elo, avec le nombre
de pistes notées et de duels. Ouvrir la page tire un nouveau duel.
- la bibliothèque s'ouvre sur l'accueil (`opens_on_home`). La ligne « Home » du panneau de gauche sélectionne cet état du catalogue avec `CatalogCommand::Show(RequestType::Home)`. L'accueil couvre toute la bibliothèque, sans sélection de tags et indépendamment de « Only show local data ». Les changements de données, les écoutes et les intentions de lecture rafraîchissent ses sections `RECENTLY PLAYED`, `RECENTLY IMPORTED`, `NOT PLAYED IN A WHILE` et `RECENTLY UPDATED TAGS`. Chaque section non vide affiche des lignes entières sur toute la largeur (2 lignes, 1 pour `NOT PLAYED IN A WHILE`, colonnes d'au moins 180 px ou 210 px pour les tags, dans `components/home.rs`). Un album ou un artiste ouvert depuis l'accueil y revient à la fermeture. Les albums peuvent être déposés sur un tag. Les tags filtrent le catalogue et reçoivent les dépôts. Les albums et les tags ont un menu contextuel.
- elle affiche les vues accueil, pistes, albums et artistes (commandes `Show(RequestType)`, `SetLocalOnly(bool)`) ; un album ou un artiste s'ouvre dans le panneau de détail (ci-dessous), jamais en page du catalogue ;
- les albums et les artistes s'ouvrent toujours dans le panneau de détail, un seul mécanisme (ADR 0016). Le panneau est la pile `StackId::Desktop`, tenue par le cœur et montrée (`ShowStack(Desktop)`) au début de chaque session de bibliothèque : `Push { version, stack, route, title, track }` empile (sans copie si la même route est déjà en haut : elle garde son titre), `Close { stack, entry }` retire une entrée et celles au-dessus, `CloseAll(stack)` vide la pile ; `Push` porte la `NavigationVersion` de la pile Desktop dernière publiée (`SidePanel::version`) et le cœur l'ignore si les entrées de la pile ont changé depuis ; `Close` nomme son entrée, donc un second Retour pour la même page ne fait rien ; toute ouverture (carte ou ligne du listing, album d'un artiste, lecteur, recherche, « Go to album / artist » d'un menu, artiste cité sous le titre d'un album) passe par `TapeRoot::open_detail(page, titre)`, avec le nom que l'écran montre. Le cœur publie toutes les piles (`AppView::navigation`) et le détail de l'entrée du haut (`AppView::detail`, `Detail { entry, item }`) ; il suit le renommage d'un album (même `EntryId`) et retire une entrée sans piste ; une entrée impossible à charger reste, avec l'erreur, et le détail est effacé, sauf si c'était le sien. Le bureau garde la pile Desktop publiée et, pour chaque `EntryId` dont le détail est arrivé (`SidePanel::scrolls`, créé une fois), son défilement (`ScrollHandle`) : revenir en arrière retrouve le détail dessous tel qu'il était. Le panneau dessine un seul détail, le dernier publié (`SidePanel::drawn`), et tout suit son entrée : le contenu, le défilement, le contrôle Retour, son libellé et l'entrée que Retour ferme (celle du haut si aucun détail n'est dessiné : une page en chargement, ou dont le chargement a échoué ; un second Retour pendant que l'entrée découverte se charge vise la page déjà fermée et ne fait rien). Il est dessiné tant que cette entrée est dans la pile Desktop ou vient d'être fermée par Retour (son détail et son défilement restent jusqu'à l'arrivée du détail de l'entrée découverte) ; jamais après `CloseAll`, pour qu'une nouvelle page n'affiche pas l'ancienne un instant. La carte ou la ligne en évidence est celle de ce détail, et aucune quand la pile est vide. Dans Settings → Browsing, « Albums and artists in a side panel » (par défaut, actif) choisit où le panneau se dessine : à droite du contenu, à gauche de la file de lecture quand elle est visible, ou, réglage coupé, en pleine vue à la place du listing (et de son en-tête), le mode « page ». Choisir un listing (`show_catalog`, le seul point d'envoi de `Show`) ferme alors le panneau (`CloseAll(Desktop)`) car il couvre le listing ; avec le panneau à côté, il reste d'un listing à l'autre. À côté du listing, Retour (chevron, infobulle « Back to <titre de l'entrée dessous> », seulement si une entrée est sous celle dessinée ; il envoie `Close` pour l'entrée dessinée) et la croix (`CloseAll(Desktop)`, infobulle « Close ») flottent ensemble en haut à droite, sur le détail, pour laisser à la pochette le coin en haut à gauche ; le titre garde de la place à droite pour eux. En pleine vue, une barre montre à gauche « ← <titre de l'entrée dessous> » (« ← Back » s'il n'y a rien dessous, où il ferme le panneau) et à droite la croix ; elle est là même sans détail (page en chargement, ou dont le chargement a échoué). Échap efface d'abord une sélection de pistes visible, puis fait comme Retour (`Close`) ; le bouton Retour de la souris fait de même. Le panneau conserve sa largeur et affiche le détail précédent jusqu'à l'arrivée du nouveau, puis revient en haut. Un fond neutre signale la carte ou la ligne dont le détail est affiché. Le bord gauche permet de le redimensionner. Quand la fenêtre ne laisse pas 300 px au panneau (la place restante une fois que le listing a la largeur de deux colonnes d'albums, `listing_space`), il se dessine aussi en pleine vue, avec la mise en page d'une page. C'est un choix de rendu (`SidePanel::full_view`, décidé une fois par image dans `update_side_panel_layout`, d'après la place de la fenêtre et la pile Desktop non vide, pas l'arrivée du détail : une page en chargement couvre déjà le listing, et `uncover_listing` la ferme) : le cœur garde « listing + panneau », le listing n'est ni modifié ni dessiné, et la sélection, les menus, le glisser, la lecture et l'éditeur restent ceux du panneau. La pleine vue due à la largeur ne se quitte qu'à 340 px de place pour le panneau (`is_full_view`, hystérésis) ; la sélection du listing, masquée en pleine vue, ne compte pas pour Échap. Le réglage et la largeur sont propres à l'appareil ;
- l'en-tête d'un album ou d'un artiste (`src/components/detail_header.rs`) a la même structure : une image (la pochette de l'album, cliquable pour la voir en grand ; pour l’artiste, une photo choisie via Deezer ou depuis un fichier local) à côté du texte, qui passe dessous dans le panneau étroit. Sous le texte : `Play` | `Shuffle`, puis `Add to queue` (icône, seulement si la file n'est pas vide, actif quand l'élément a des fichiers locaux), puis `⋯` (« More », où se trouve `Play next`). `⋯` et le clic droit sur l'image ouvrent le menu de cet album ou de cet artiste seul (`open_collections_menu`), jamais fusionné avec la sélection du listing, contrairement au clic droit d'une carte ou d'une ligne (`open_collection_menu`) ; celui d'un seul artiste, hors Unknown artist, contient `Rename artist…` après `Edit metadata…`. L'artiste d'un album est un lien qui l'ouvre ;
- le panneau de gauche contient la recherche (Ctrl-P / ⌘P), les entrées All Music (Tracks / Albums / Artists), la liste des tags et, en bas, un texte qui nomme le mode qu'un clic affiche, « Only show local data » ou « Show all library », avec le point des tags allumé tant que seules les données locales sont montrées ; Ctrl-B / ⌘B le masque, comme l'onglet en bas de la gouttière gauche du contenu, sous la barre de défilement et loin des contrôles de l'en-tête : une boîte du trait du panneau, sans trait à gauche (le bord du panneau, ou de la fenêtre quand il est masqué, en tient lieu), centrée sur le trait au-dessus du texte du bas (22 px de haut), des 4/5 de la gouttière, avec un chevron vers où le panneau va ; l'en-tête du contenu et la ligne de tri sous lui ne sont pas séparés par un trait ; son bord droit se glisse pour le redimensionner entre 180 et 400 px, largeur gardée dans les réglages de l'appareil (`sidebar_width`) ; un nom de tag a au plus 64 caractères (`MAX_TAG_NAME_CHARS`, vérifié par les opérations et par la table `tags`), et les champs de nom n'en acceptent pas plus ; chaque vue de tags liste des pistes et les entrées All Music ramènent à la bibliothèque entière ; l'en-tête du contenu affiche le nombre, la durée et la taille sur l'appareil de ce qui est listé ;
- la vue pistes est virtualisée et ses colonnes de métadonnées sont configurables, avec statut du fichier (local, distant, téléchargement), titre, album, artiste, année, numéro de piste et durée ; chaque colonne de l'en-tête se clique (`SortBy::clicked`), montre sa flèche et son rang dans le tri (`Artist ↑1`, `Album ↑2`), la première clé en gras ; la grille d'albums a les mêmes clés de tri (titre, artiste, année), dans une ligne à la place de l'en-tête des colonnes (`sort_row`), et ses cartes affichent l'artiste et l'année, la page album `Artiste · année` (`src/components/sort_header.rs`, qui porte aussi les largeurs de colonnes partagées par l'en-tête et les lignes) ; elle charge les pistes par fenêtres de 1024 lignes et ne redemande pas une fenêtre tant que les lignes visibles sont dans celle déjà demandée et qu'aucune vue n'est arrivée (sinon l'app abandonne chaque réponse pour la demande suivante) ;
- la racine possède la position de défilement de chaque vue (`TapeRoot::scroll`, `src/root/scroll.rs` : pistes, albums, artistes, accueil), pour qu'elle survive au remplacement de l'élément par une page : elle suit la vue qui arrive, jamais la commande envoyée (rien au `dispatch`) : chaque listing garde un ancre logique (`ScrollAnchor` : item visible en tête + fraction de ligne, ou position dans la marge haute) projeté en pixels au `prepaint` selon la géométrie courante (colonnes, hauteur de ligne, marge haute), de sorte que redimensionner la fenêtre, glisser le panneau latéral ou changer la densité / taille du texte laisse le même item en place sans dérive ni clignotement ; les positions sont indexées localement par la vue, son tri complet et le filtre `local_only`, indépendamment du `CatalogVersion` (ADR 0015) ; changer de vue garde l'ancre de celle quittée et rend à la nouvelle la sienne si sa vue, son tri et son filtre correspondent (pendant que `tape-app` recharge directement la fenêtre mémorisée), ou le haut sinon ; les pages détail s'ouvrent en haut ;
- les listes pistes, albums et artistes ont un rail (`src/components/rail.rs`, un état `RailState` par rail dans `TapeRoot::rails`) : du côté choisi dans Settings, au bord de la zone qui défile, centré sur 80 % de sa hauteur, sans pouce, absent tant que le contenu ne défile pas. Un trait par entrée de `rail.ticks` (le trait `i` est la ligne `i * step`, placé à sa part de `total_count`) ; celui du premier élément visible lu sur `AnchoredScrollHandle` est plus grand. Le pointeur sur le rail agrandit les traits voisins (courbe en cosinus, nulle à 3 traits) et affiche une carte vers le contenu avec l'étiquette du trait le plus proche (aucune pour une valeur `None`) ; un clic saute à l'ancre de sa ligne, et glisser le long du rail enchaîne les sauts jusqu'au relâchement. Le panneau tracklist n'est pas une liste du catalogue : il a une barre de défilement simple (`src/components/scrollbar.rs`, pouce et clic) ;
- un titre de contenu apparaît quand une sélection de tags est active ;
- le modal de recherche, dont le haut reste là où serait celui d'une carte pleine hauteur (500 px) centrée, de sorte que le champ ne bouge pas en tapant, affiche une liste unique classée par pertinence (artistes, albums et pistes) quand un texte est saisi, et les 10 derniers éléments cliqués sur cet appareil (« Recent » / « Clear ») quand le champ est vide ; un artiste ou un album ouvre sa page, une piste ouvre son album, chaque ouverture l'enregistre dans l'historique, et le clic du milieu sur une piste la met en `Play next` ;
- le header de fenêtre expose le bouton settings, le bouton d'import et `Receive music` (si l'appareil sait importer), Library care (icône balai) — des icônes nommées par leur infobulle — et, pendant un téléchargement, un bouton `Downloads` ; ils sont à gauche, et à droite sous macOS ;
- le modal Settings (`src/components/settings_modal.rs`), accessible depuis le bouton du header, Ctrl-, / ⌘-, ou le menu Tape sur macOS, s'ouvre sur Devices & sync (Appearance sans bibliothèque) et a une barre latérale groupée par portée : la bibliothèque ouverte (Devices & sync : appareils, `Sync now`, `Add a device`, `Remove` sur les autres, puis `Leave library` en deux clics ; Storage : téléchargements automatiques, marge d'espace libre, pistes sur l'appareil, dossier des fichiers et export ; Listening : statistiques d'écoute ; Ranking : duels Elo), cet ordinateur (Appearance, Browsing, Playback, Notifications) et About Tape (mises à jour, signaler un problème, statistiques d'usage). Sans bibliothèque (onboarding), seules les pages de l'appareil, Storage compris, sont là. Le contenu d'une page défile jusqu'aux bords droit et bas de la carte ; seule la barre de défilement s'arrête au-dessus de l'arrondi ;
- tous les modals ont la même carte : bornée à la fenêtre (marge de 16 px), en-tête (`dialog_header`) et pied (`dialog_footer`, boutons `secondary_button` / `primary_button` à droite) fixes, seul le milieu défile ;
- l'import (`Import music`) n'a qu'un pied : `Cancel` avant le choix, `Pick another…` et `Import` sur l'aperçu, `Stop importing` pendant, `Done` à la fin ;
- le modal `Downloads` liste les téléchargements en cours, avec `Cancel`, `Cancel all` et `Retry` ; un modal `Not enough space` apparaît quand un téléchargement ne tient pas sur le disque ;
- elle affiche un écran de démarrage dédié quand il n'y a pas de bibliothèque, avec `Create library` et `Join a library`, et un écran « Your library is empty » avec `Import music` quand elle est vide ;
- le code d'invitation tapé reste local à la UI ; sa soumission passe par `OnboardingCommand::JoinLibrary { code }`, et une erreur revient par le statut de l'écran de démarrage ;
- un clic sur une piste locale l’insère juste après la piste en cours et la lance immédiatement, sans dialogue de remplacement ni changement de la file (`PlaybackCommand::PlayTrackNow`) ; les pistes absentes de l'appareil ne se lancent pas ;
- les boutons `Play` et `Shuffle` (en-tête des listings, détails album et artiste) lancent la vue affichée (`Order::Canonic` ou `Order::Random`) et sont inactifs sans piste sur l'appareil ;
- Ctrl/⌘-clic et Shift-clic sélectionnent plusieurs éléments d'un même genre : des pistes, dans la liste des pistes comme dans les détails album et artiste du panneau, des cartes de la grille des albums, des lignes de la liste des artistes ; pas l'accueil, qui mélange les genres (une seule règle, `src/root/selection.rs` : un clic simple joue la piste ou ouvre l'album ou l'artiste et vide la sélection, Ctrl/⌘ bascule une ligne, Shift étend depuis l'ancre dans les lignes affichées ; sur la page artiste les lignes se comptent à travers les albums) ; la sélection garde chaque élément à sa ligne dans le listing, de sorte qu'elle reste dans l'ordre du listing même à travers plusieurs fenêtres chargées ; elle est vidée quand arrive une autre vue, ou la même dans un autre ordre (`ListingScroll::show`, pas à l'envoi d'une commande), et par Escape ou après une édition de métadonnées depuis un menu ;
- le clic droit sur une piste ouvre un menu qui agit sur la sélection si la ligne en fait partie (une piste : `Play next`, `Add to queue`, `Tags…`, `Edit metadata…`, `Download`, `Remove from this device`, `Export…`, `Give to someone nearby`, `Delete from library…` ; plusieurs : `Add to tag…`, `Edit N tracks…`, `Download`, `Remove from this device`, `Export…`, `Give to someone nearby`, `Delete from library…`) ; celui d'une carte d'album ou d'une ligne d'artiste, pour la sélection si elle en fait partie (`Play next`, `Add to queue`, `Add to tag…`, `Edit metadata…` ou `Edit N albums…`, qui édite toutes leurs pistes, `Download`, `Remove from this device`, `Export…`, `Give to someone nearby`, `Delete from library…`) ; un glisser d'albums ou d'artistes sur un tag y ajoute leurs pistes ; celui d'un tag du panneau ou de l'accueil (`Play next`, `Add to queue`, `Download tag`, `Remove from this device`, `Export tag…`, `Give to someone nearby`, `Delete tag…`). Une suppression n'existe que dans ces menus, en dernière entrée après un séparateur, et passe par une confirmation (`src/components/confirmation.rs`, carte partagée avec `Remove from this device`) : le texte annonce le nombre de pistes supprimées de la bibliothèque sur tous les appareils (`CatalogCommand::DeleteTracks`) ou le tag supprimé (`TagCommand::DeleteTag`) ; Escape et `Cancel` la ferment, rien ne confirme au clavier ;
- le sélecteur de tags (`Tags…`, `Add to tag…`, bouton tag d'une ligne) a une cible : une piste (les tags se cochent et se décochent, `New` crée un tag pour elle), plusieurs pistes, des albums ou des artistes (un clic ajoute à ce tag et ferme le menu ; pas de `New`) ;
- glisser-déposer (`src/components/drag.rs`) : toute ligne de piste (liste, détail album ou artiste du panneau) se glisse, avec la sélection si elle en fait partie, ainsi qu'une carte d'album, une ligne d'artiste ou un tag (panneau ou accueil) ; une ligne de tag s'allume au survol et reçoit le dépôt (`AddTracksToTag`, `AddAlbumsToTag`, `AddArtistsToTag`). Dans le listing ordonné d'un tag, déposer sur une autre ligne réordonne toujours. Glisser des pistes, albums, artistes ou un tag hors de la fenêtre les exporte dans un dossier temporaire (`ExportScope`, jusqu'à 50 pistes / 256 Mo ; pour les sélections plus grandes, un toast oriente vers `Export…` du menu contextuel) ; l'export d'un tag inclut ses pistes, son `.m3u8` et son image `tag_*.jpg`. Déposer des fichiers ou dossiers externes sur la fenêtre ou dans le modal `Import music` ouvre l'aperçu d'import (en ignorant les chemins internes au dossier de fichiers de Tape). GPUI ne commence un glisser qu'une fois le pointeur déplacé et ne délivre pas le clic qui le termine : un clic reste un clic ;
- elle affiche la piste courante, la position et quelques erreurs utilisateur simples ; la position avance par repaint toutes les 500 ms pendant la lecture, à partir de la position portée par l'état du player ;
- la touche de sortie audio de la barre du lecteur (avant la répétition, allumée quand des enceintes AirPlay sont choisies) ouvre un menu : « This computer », puis une entrée par enceinte AirPlay trouvée sur le réseau, les enceintes choisies cochées, ou grisées « (unavailable) » si elles ont disparu. Le choix vaut pour la session et déplace la lecture en gardant la position ;
- elle permet de scrubber la barre de progression à la souris avec `seek` au relâchement ;
- le panneau tracklist (Ctrl-Alt-B / ⌘-Alt-B) affiche la file applicative réelle (déjà jouées, à venir, file d'attente), se centre sur le morceau courant à l'ouverture et expose une action `Clear` ;
- le panneau tags liste les tags connus avec leurs compteurs ; un clic filtre, `Reset` annule le filtre, le bouton `+` ouvre le modal `New tag` et le clic droit ouvre le menu du tag (voir plus haut) ;
- la vue pistes expose un bouton tag par piste, avec un menu scrollable qui place les tags déjà assignés en tête et permet d'ajouter/retirer un tag ;
- le menu tag de piste peut ouvrir le modal `New tag` ;
- les icônes passent par un `AssetSource` GPUI dédié et un module `icons` ;
- la police de l'interface, IBM Plex Sans (Regular, Medium, SemiBold, Bold), et celle des compteurs (durées, années, numéros, effectifs : `ui::mono`), IBM Plex Mono (Regular, Medium, SemiBold), sont embarquées dans le binaire (`assets/fonts`, chargée par `assets.rs`) et nommée sur l'élément racine, ainsi que sur les infobulles et les aperçus de glisser-déposer que GPUI place hors de lui : le texte ne dépend pas des polices du système (seulement pour les glyphes qu'elle n'a pas, comme le japonais) ;
- les SVG restent éditables directement dans `../../assets/icons/*.svg` et se dessinent en `black` (GPUI les utilise comme masque, voir `../../assets/icons/README.md`) ;
- le modal d'import (`560 px`) offre une zone de dépôt glisser-déposer et deux boutons (`Choose files…` et `Choose folders…`, sélection multiple), compte les fichiers audio, playlists et images de tag, puis affiche une barre de progression et un message par phase pendant l'import ; `Stop importing` l'interrompt ;
- le modal `Join a library` saisit le code affiché par l'autre appareil ;
- `Give to someone nearby` inclut les pistes locales dans l’ordre du tag, sa description et son image.
- `Give to someone nearby` et `Receive music` (`src/components/share_modal.rs`, ADR 0019) ouvrent un même modal, qui montre l'état du partage publié par le core (`StatusViewModel::share`) : le code et son QR d'un côté, le champ du code (avec ou sans tirets) puis ce qui est offert, avec sa pochette, `Accept` et `Decline` de l'autre, la progression et la fin. Un partage entre deux appareils d'une même bibliothèque dit « Same library — no transfer needed ». Fermer le modal annule ou refuse le partage, sauf pendant le transfert : `Hide` le laisse continuer, le bouton `Receive music` de l'en-tête devient alors son anneau de progression et rouvre le modal, et un toast dit la fin ;
- les vues album/artiste et la liste des pistes affichent les pochettes locales, avec fallback visuel ;
- les boutons de téléchargement existent sur les pistes, albums, artistes et tags ; ils appellent les commandes de `tape-app` ;
- l'éditeur de métadonnées s'ouvre par `Edit metadata…` (une piste), `Edit N tracks…` (sélection), `Edit metadata…` ou `Edit N albums…` / `Edit N artists…` d'un album ou d'un artiste (toutes leurs pistes), Ctrl-I / ⌘I (sélection) : chaque champ (titre, artiste, artiste d'album, album, piste, disque, année, pochette) est Keep / Set / Clear, un champ dont les pistes diffèrent affiche « Mixed » et reste Keep tant qu'on n'y tape rien ; titre et artiste sont requis, les nombres sont des entiers positifs ;
- `Save` écrit seulement ce qui diffère, en une transaction comparée aux valeurs chargées (`TapeApp::edit_tracks`) : si un champ a changé ailleurs, rien n'est écrit, le modal reste ouvert et montre la nouvelle valeur ; Escape avec des changements demande un second Escape ;
- le bouton `Edit` posé sur la pochette ouvre l'écran « Cover » (`src/components/cover_search.rs`, partagé avec Library care) : il lance dès son ouverture une recherche MusicBrainz / Cover Art Archive, montre la taille de chaque pochette proposée, et sa première tuile choisit un fichier local ; l'image est préparée par `TapeApp::prepare_cover` au moment du `Save` ;
- Library care (icône de la barre supérieure) lance un scan local avec `TapeApp::scan_library`. Les constats forment une liste défilante filtrable (`src/components/library_care.rs`) : chaque carte montre la raison, un champ texte prérempli quand la correction porte sur une valeur (nom de tri, nom d’artiste, album, année), `Not a problem` (masqué pour la session) et un bouton principal qui nomme l’action (`Set sort name`, `Rename artist for 16 tracks`) ; les constats sans correction ouvrent un écran dédié. Les numéros de piste manquants ouvrent un écran dédié par piste (`src/components/track_order.rs`) avec champs Disque et Piste éditables par ligne et suggestion optionnelle sur clic depuis MusicBrainz (appariement local des titres, désambiguïsation des éditions et multi-disques avant sauvegarde atomique), les pochettes (écran « Cover », recherche lancée à l'ouverture) peuvent être choisies par fichier ou recherche en ligne et les doublons sont comparés côte à côte ; ces écrans ont l'en-tête « ← Library care / titre » (✕ ferme tout).
- Pour une année manquante, la revue cherche automatiquement la première parution dans MusicBrainz à l’ouverture du défaut. L’année peut aussi être saisie à la main, puis validée avec `Save`.
- `Rename artist…`, dans le menu d'un artiste ou dans un résultat `Artist names`, met à jour en une transaction les crédits d’artiste et d’artiste d’album qui portent ce nom.
- `src/components/text_input.rs` est un vrai champ texte (IME, sélection, presse-papiers, Tab), porté de l'exemple `input.rs` de GPUI ; l'éditeur, la recherche, `New tag`, le nom de bibliothèque et le code d'invitation l'utilisent ;
- les champs texte suivent les raccourcis du système pour les mots, les extrémités de ligne et le presse-papiers. Ils gardent 100 étapes d’annulation et de rétablissement, en regroupant la frappe jusqu’au mot suivant ou au déplacement du curseur, et chaque composition IME. Sous Linux, le clic du milieu colle la sélection primaire ;
- les textes à lire se sélectionnent à la souris et se copient avec Ctrl-C ou ⌘C. La sélection appartient à l’élément qui a le focus, dans les dialogues, les pages de détail, les statistiques et les messages ;
- les modals et menus forment une pile (`TapeRoot::overlays`, `src/root/overlays.rs`) : seul le dernier prend les touches. Un menu au sommet est retiré avant toute ouverture ; l'éditeur ouvert depuis Library care se pose au-dessus d'elle ; tout autre modal remplace la pile. Escape (action `Dismiss`, contexte `Tape` ou `TapeOverlay`) ferme le sommet : l'éditeur et Library care gardent leurs deux temps (second Escape, retour à la liste) ; la confirmation de remplacement de la tracklist, hors pile, répond « non » d'abord ;

TODO proche :
- renommer un tag ;
- travailler la navigation, l'input de recherche et les surfaces avant de discuter polish visuel sérieux.

Flux icônes actuel :
- le code UI référence des `Icon` logiques, pas des noms de fichiers dispersés ;
- `assets.rs` branche `GPUI::AssetSource` sur `../../assets/` (partagé avec mobile) ;
- `icons.rs` mappe chaque icône logique vers `icons/*.svg` ;
- le rendu passe par `svg().path(...)` avec `text_color(...)`, donc la couleur vient du style plutôt que du fichier SVG.

## Ne doit pas faire

- accéder directement au stockage ;
- réimplémenter le modèle métier ;
- parler au réseau sans passer par la couche applicative.

Le remplacement d'une tracklist avec des pistes encore à jouer demande confirmation
(Cancel / Erase and play). Les clics dans la tracklist déplacent la tête sans confirmation.
Les flèches du panneau et de Queue parcourent les pages ; le glisser-déposer échange les
pistes entre historique, pistes à venir et ajouts, sauf la piste courante.

The single-track metadata editor shows read-only file size, format, bitrate (kb/s)
and sample rate (Hz). Technical audio properties are probed from the local file
on a blocking worker; unavailable properties are labeled “Unavailable”.

### Partage direct avec Android sous Linux

Un partage n'a qu'un code, et Tape choisit le réseau (ADR 0019, section 3).
Si l'ordinateur et le téléphone n'en ont pas en commun, l'ordinateur rejoint
le point d'accès temporaire du téléphone avec NetworkManager (`nmcli`), et le
modal prévient qu'Internet peut être coupé. À la fin, Tape supprime le profil
temporaire et demande à rétablir la connexion précédente.
