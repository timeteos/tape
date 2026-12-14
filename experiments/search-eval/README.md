# search-eval

Known-item search benchmark for a music library: which method finds what
someone is looking for, from what they actually type?

A library is loaded; targets (tracks, albums, artists) are drawn at random;
for each target, queries are generated (the exact name, first letters, a typo,
the artist and a word...); every method answers every query; the first 5
results of the target's section are scored; failures are weighted by how bad
they are (missing an exact name costs far more than missing a typo).

It is a standalone crate (its own `[workspace]`), so that a pre-release Turso
never touches the app's lockfile. It reads nothing from the app.

## Run

From the repository root:

```sh
cargo run --release --manifest-path experiments/search-eval/Cargo.toml
cargo run --release --manifest-path experiments/search-eval/Cargo.toml -- --list
cargo run --release --manifest-path experiments/search-eval/Cargo.toml -- --methods prefix,prefix-typo --seeds 1,2
cargo run --release --manifest-path experiments/search-eval/Cargo.toml --no-default-features   # without Turso
cargo test --release --manifest-path experiments/search-eval/Cargo.toml
```

| option | default | |
|---|---|---|
| `--library <file>` | `fixtures/library.tsv` | the library |
| `--absent <file>` | `fixtures/absent.tsv` if present | names that must find nothing |
| `--seeds 1,2,3` | `1,2,3,4,5` | one draw of targets and queries per seed |
| `--tracks` `--albums` `--artists` | 50, 25, 25 | targets per seed |
| `--absent-count` | 20 | absent names asked per seed |
| `--methods a,b` | all | by name, see `--list` |
| `--out <dir>` | `results/<library name>/` | output folder |
| `--no-timings` | off | write 0 for every duration |
| `--show <query>` | | print what each method displays for this query, no scoring; repeatable |

A run depends on the seeds and the library only, never on the method list or
order. To check it: run twice with `--no-timings` and compare
`results.csv` (`cmp`/`diff`); the tests do this too. Timings are the only
thing that differs between runs. Rust's PRNG crates are not used: `src/rng.rs`
is a 20-line splitmix64, so results do not depend on a crate version.

Output, in `--out`:
- `results.csv`: one line per (seed, method, target, query): seed, method,
  section, target, query_type, weight, query, raw_rank, adjusted_rank,
  display_rank, gain, artists_shown, albums_shown, tracks_shown, micros, plus
  `first_shown` (what came first in the target's section, for failures) and
  `failed` (the method panicked: counted as an empty result). Ranks are 0
  based; empty when the target was not in the list.
- `report.md`: parameters to reproduce the run (library path and content hash,
  seeds, counts, git commit), overall ranking, the top two compared per seed,
  mean gain by query type, found-first / top-5 shares, the weighted failure
  breakdown, speed and footprint, the 10 worst failures of each method,
  absent names, and a computed `Best method` line (tied or not, with the
  reason).

The committed reports are `results/library/report.md` (the fixture) and
`results/music/report.md` (a personal library of 686 tracks), both with 20
seeds: `--seeds $(seq -s, 1 20)`, about 5 minutes for the fixture. The
`results.csv` files (80 MB each) are not committed; a run with the same seeds
and library writes them again, identical apart from timings.

## Library

`fixtures/library.tsv`: tab separated, with a header
`title artist album album_artist track disc year` (the last three may be
missing or empty). A file with no header and 4 columns (title, artist, album,
album artist) is also accepted. `scripts/read_tags.py <music folder> <out.tsv>`
writes this format from a folder of audio files (needs `mutagen`; reads the
music, writes only the output).

`scripts/fetch_library.py` builds the committed fixtures from MusicBrainz
core data (CC0): `fixtures/library.tsv` and `fixtures/absent.tsv`
(`kind name`), artists in `scripts/artists.txt` and names kept out of the
library in `scripts/absent.txt`.

Items are what the app's catalog sees: tracks; albums `(album, album artist or
artist)`, none when the album is empty; artists, the distinct values of
`artist` and `album_artist`, as credited (the full credit string).

## Scoring

- A target's **rank** is its position in its own section's list. The app
  shows the first 5 of each section; the CSV also records the position in the
  whole display (artists, albums, tracks, each cut to 5), for information.
- **Same names.** Several tracks can carry the very same name ("Intro",
  remasters), and a query cannot tell them apart. `adjusted_rank` counts only
  the hits above the target whose folded name differs from the target's (for a
  track, only the title counts). Scores use the adjusted rank; the raw rank is
  recorded.
- **Gain** by adjusted rank: 1st 1.0, 2nd 0.7, 3rd 0.5, 4th 0.35, 5th 0.25,
  else 0. An `absent` query gains 1 when nothing at all is shown, else 0.
- **Weights** say how bad a failure is. The overall score is the mean gain over
  all queries, each counting for its type's weight. A query type that does not
  apply to a target is not asked for it (it is not counted as a failure).
- **Per seed**: overall score of each seed; the report gives mean, min, max.
  The top two are compared with a paired per-seed difference. The leader is
  only called clearly better when it wins on every seed; the report says so
  plainly when the gap is within the seed-to-seed spread. `Best method` lists
  every method the leader does not beat on all seeds as tied with it.
- **Weighted failures**: for each query type, the share of the run's total
  weight a method lost; this shows where it loses most.

### Query types and weights

| query | weight | |
|---|---|---|
| `exact` | 10 | the name as tagged |
| `lowercase` | 10 | |
| `uppercase` | 3 | |
| `no_accents` | 8 | when the name has accents (`Bjork`, `Mo` for `Mø`) |
| `no_punctuation` | 8 | when it has punctuation: run together (`acdc`, `dont`) or spaced (`2 2 5`), chosen at random |
| `first_word` | 5 | when several words |
| `first_8`, `first_5`, `first_3` | 6, 4, 2 | first letters, when the name is longer |
| `later_word` | 3 | a random later word of 4+ letters |
| `two_words_reversed` | 2 | |
| `track_and_artist` | 8 | tracks: first word(s) of the title + the artist's main word |
| `artist_and_track` | 6 | tracks, the other way round |
| `album_and_artist` | 6 | albums |
| `typo_swap`, `typo_missing`, `typo_extra`, `typo_keyboard` | 3 | one edit in a word of 5+ letters, never its first letter |
| `first_5_with_typo` | 2 | |
| `typo_first_letter` | 1 | a QWERTY neighbour for the first letter of the first word |
| `two_typos` | 1 | in a word of 8+ letters |
| `inside_word` | 1 | 3-5 letters from inside a word of 6+ |
| `absent` | 5 | a name from `absent.tsv` that the code verified is not in the library |

Why these weights: typing the name as tagged, or in lower case, is the
baseline every method must pass (10); accents, punctuation and artist + title
are daily habits (6-8); first letters are what incremental typing produces
(2-6); typos happen but the user can retype (1-3).

Names containing a letter that NFKD does not decompose (`Mø`, `Łódź`) test the
tokenizer: `no_accents` types `Mo`; the default tokenizer does not map `ø` to
`o`, the `ascii` tokenizer does.

## Methods

`cargo run ... -- --list` prints the registry. Word-based methods share the
matching and ranking in `src/methods/rank.rs`.

| method | |
|---|---|
| `like` | what the app did before the trigram index: the whole trimmed query as a substring of `lower(title)`, `lower(artist)` or `lower(album)`; SQLite's `lower` is ASCII only. Sections by substring of their own name. |
| `prefix` | every query word must start a word of the track's title, artist or album. Folds accents and case, drops apostrophes, splits on anything not alphanumeric. |
| `prefix-ascii` | `prefix` with a second tokenizer that also maps letters NFKD keeps (`ø`, `ł`, `ß`...). Shows how a tokenizer is added. |
| `prefix-joined`, `prefix-typo-joined`, `prefix-typo-anyletter-joined` | the same methods with `JoinedWords`: maps letters like `prefix-ascii`, and a punctuated word is also found under its other spellings (`AC/DC` by `ac`, `dc`, `acdc`; `Ain't` by `aint`, `ain t`; `M.B.O.` by `mbo`). |
| `prefix-typo` | `prefix`; only when that finds nothing at all, the same allowing typos: optimal-string-alignment edit distance from the query word to the closest start of a word, same first letter, 1 edit from 4 letters, 2 from 8. |
| `prefix-typo-anyletter` | the same without requiring the first letter. |
| `prefix-typo-always` | exact and typo matches together, exact ranked above: measures the noise of always correcting. |
| `nucleo` | Hummingbird's method: `nucleo_matcher`, `CaseMatching::Smart`, over "artist", "album albumartist", "title artist", by score. |
| `prefix-nucleo` | `prefix`, and `nucleo` only when it finds nothing. |
| `trigram`, `trigram-70`, `trigram-80` | character trigram containment on folded text in memory, threshold 0.6 (see `src/methods/trigram.rs` for why), 0.7, 0.8. |
| `turso-trigram-bm25`, `turso-trigram-cut50`, `turso-trigram-cut70` | the same trigrams through Turso's FTS: folded, padded columns, ngram tokenizer with `min_gram = max_gram = 3`, the query's trigrams ORed, order by `fts_score` only. `cut` keeps hits at or above that percentage of the best score. An item sharing one trigram matches, so `absent` scores 0. |
| `turso-trigram-bm25-one-index`, `turso-trigram-cut50-one-index` | the same with a single index on `tracks`: FTS cannot index a view, so this is the shape that fits albums and artists being views. Their sections query the artist, album and album artist columns, and keep the best score per artist or album. |
| `turso-trigram-rerank` | the database finds candidates, Rust applies the threshold and order of `trigram` to the returned text. Same results as `trigram` (a test asserts it), but about 13 times slower on 10,000 tracks. |
| `turso-fts-default` | Turso FTS, default tokenizer over title, artist, album; words ANDed, the query sanitized to plain words. Whole words only: Turso's FTS has no prefix query. |
| `turso-fts-ngram` | the same with the ngram tokenizer (2-3 letters). Words of one letter are dropped from the query (the database refuses them). |
| `turso-fts-prefix` | stored folded prefixes (`four` -> `f fo fou four`) with the whitespace tokenizer, so a whole-word match is a prefix match. Same results as `prefix` (a test asserts it). |

The Turso methods build a real database in `target/turso-eval/` (removed at
the end), create the FTS index after loading (inserting into a live index
costs about 2 ms a row), and rank in Rust with the same rules as `prefix`.
The FTS methods are tested on Turso 0.9.0-pre.2 only (`=` pinned).

### Ranking shared by the word-based methods

- Artists: every query word starts a word of the artist. Level 0 the name
  equals the query, 1 it starts with it, 2 the rest.
- Albums: every word in the album or its artist, at least one in the album
  title. Level 0/1/2 on the title as for artists.
- Tracks: level 0 the title equals the query, 1 it starts with it, 2 every
  word is in the title, 3 the rest.
- Order: fewer corrected letters first, then the level, then alphabetical
  (tracks: artist, album, disc, track number, title). With the level first,
  `radohead` would put "Redhead Girl" (the word is in the title, two letters
  off) above Radiohead's tracks (one letter off); the fewer-corrections-first
  order puts Radiohead first. Without typo tolerance all hits have 0
  corrections, so only the level and the alphabet count.

## Add something

**A method.** Implement `Method` (`name`, `prepare`, `search`, optionally
`footprint`) in a file under `src/methods/`, declare the module in
`src/methods/mod.rs`, add `Box::new(...)` to `all()`. `search` returns ids
(`Results`: indexes into `library.artists`, `.albums`, `.tracks`) best first.
It must be deterministic. A panic is caught and counted as an empty result.

**A tokenizer.** A struct implementing `Tokenizer` in `src/text.rs` (`name`,
`words`), then one line in `all()`: `Box::new(Prefix::new(MyTokenizer,
Mode::Exact))`. A tokenizer whose `name()` is not `folded` is added to the
method's name (`prefix-ascii`). Implement `index_words` too if items should be
found under more spellings than queries are split into (see `JoinedWords`).

**A query type.** One line in the `TYPES` table of `src/queries.rs`: name,
weight and `fn(&Target, &mut Rng, &Library) -> Option<String>`; `None` means
it does not apply to that target. The `Rng` is derived from the seed, the
target and the type name, so adding a type never changes the other queries.

## Layout

```
src/main.rs        command line only
src/lib.rs         config and `execute`
src/library.rs     the library and its items; absent names
src/rng.rs         seeded PRNG
src/queries.rs     target sampling and the query table
src/score.rs       ranks, gains, weights
src/eval.rs        the run
src/report.rs      results.csv, report.md, console summary
src/text.rs        folding and tokenizers
src/methods/       the Method trait, the registry, one file per family
tests/             integration tests on a small inline library
```
