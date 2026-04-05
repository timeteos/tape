

Top panel
===========

Display info of currently playing song. Is hiddent at startup if nothing is playing.

height : 3 em
width : window width

will mostly need access to the Player, not the catalog

# Content

from left to right

## Album artwork

height will be the full height of container, and width will be the height since artworks usualy a square

## Track info

width: maximum 24 em (todo later : add an animation to scroll the text if it's too long to fit)


track title, track artist, maybe album

## Controls

Nothing fancy here : previous track ⏪, play/pause ⏯️, next track ⏩ buttons

Size is fixed

## Barre de progression

width adapt to fit the space, since all previous elements have maxed width and are left justified. Next elements will have also fixed width and will be right jusitifed

## Tracklist controls

Suffle button 🔀
Repeat button 🔁

## Tracklist view button

A simple sandwich button icon. Tapping it opens the tracklist view (will be defined later). This view is also accessible with ctrl+alt+B
For now tracklist does not need to be implemented. It is an empty list by default.

Content View
=====================

Bellow the top panel. Full width and height by default. New panels can appear on left and right (as defined later), so width will need to adapt

Will need full Catalog access, and limited Player access

# Content

None of the components bellow are to be visualy separated by lines.

## Header

### Filter button

2 em height. A button that make the filter panel appears. Don't have any idea for the button icon now. ctrl + B also make the panel appears

For now the panel is empty, but later it will list all available tags.

### Group By elements

2 em height. Left justified. At the top of container

Three buttons. They have no outline, they are only text. The selected one is bold.

**Title** (selected by default), Album, Artist

### Search button

2 em height. Right justified. At the top of the container. On click, open a search modal with text input (to be implemented later). This modal can be opened with ctrl + P

## Data Viewer

For now, only the track viewer needs to be implemented. Later, it will need also an Album viewer, and an Artist viewer.

### Attributes names

Height : 1 em

In the case of a TrackViewer, those are : Title, Album, Artist, Duration. One can be selected, and is marked with ⬆️ or ⬇️ whether it's ascending or descending sort.

### Data

list of tracks, sorted by selected attribute. later, will need to also implemnt Album View and Artist View, which will look potentially very different from a simple scrollable list.

Viewer(group: Enum<GroupBy>, filters: Vec<Tag>, sort: Enum<Attribute>)

Clicking on one element plays it.

Filter View
================

Height : same as the content view, so full height - top panel height (window height - 3 em)
Width : should be (tags.map(len).max() + 6)em, with a min at 20em and a max at 32em

Appears on the left of the window when toggled.

List all available tags. Empty for now. Selected tags will be passed to the data viewer for filtering

Track list View
================

Height : same as the content view, so full height - top panel height (window height - 3 em)
Width : should be (tracks.map(len).max() + 6)em, with a min at 20em and a max at 32em

Appears on the right of the window when toggled. List alll tracks to come, in order. Empty for now.
