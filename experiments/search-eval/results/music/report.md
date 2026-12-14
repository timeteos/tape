# Search evaluation: tape-search-eval-music

## Parameters

- command: `tape-search-eval --seeds 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20 --library ~/.cache/tape-search-eval-music.tsv --out results/music`
- library: `~/.cache/tape-search-eval-music.tsv` (686 tracks, 68 albums, 45 artists), hash `fnv1a64:724d4e5c87087920`
- absent names: `fixtures/absent.tsv` (113 usable, 20 sampled per seed)
- seeds: 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20; targets per seed: 50 tracks, 25 albums, 25 artists
- git commit: d661d7b
- queries per method: 30759
- timings recorded: yes

## Overall ranking

Mean over all queries of the gain, each query weighted by its type's weight. Per seed first, then mean, min and max over the seeds.

| # | method | score % | min % | max % | errors |
|---|---|---|---|---|---|
| 1 | prefix-typo-anyletter-joined | 95.3 | 94.0 | 96.4 | 0 |
| 2 | prefix-typo-anyletter | 95.0 | 93.3 | 95.9 | 0 |
| 3 | prefix-typo-joined | 93.6 | 92.2 | 94.6 | 0 |
| 4 | turso-trigram-bm25 | 93.4 | 92.2 | 94.4 | 0 |
| 5 | turso-trigram-bm25-one-index | 93.3 | 92.2 | 94.4 | 0 |
| 6 | turso-trigram-cut50 | 93.3 | 92.0 | 94.3 | 0 |
| 7 | prefix-typo-always | 93.2 | 91.4 | 94.1 | 0 |
| 8 | prefix-typo | 93.2 | 91.4 | 94.1 | 0 |
| 9 | turso-trigram-cut50-one-index | 93.2 | 92.0 | 94.3 | 0 |
| 10 | trigram | 93.0 | 91.8 | 94.0 | 0 |
| 11 | turso-trigram-rerank | 93.0 | 91.8 | 94.0 | 0 |
| 12 | turso-trigram-cut70 | 92.6 | 91.3 | 93.7 | 0 |
| 13 | trigram-70 | 90.5 | 89.0 | 91.4 | 0 |
| 14 | trigram-80 | 86.3 | 85.1 | 87.4 | 0 |
| 15 | prefix-nucleo | 82.5 | 80.6 | 83.8 | 0 |
| 16 | nucleo | 77.4 | 75.4 | 79.0 | 0 |
| 17 | prefix-joined | 77.0 | 75.1 | 77.9 | 0 |
| 18 | prefix | 76.6 | 74.2 | 77.6 | 0 |
| 19 | prefix-ascii | 76.6 | 74.2 | 77.6 | 0 |
| 20 | turso-fts-prefix | 76.6 | 74.2 | 77.6 | 0 |
| 21 | turso-fts-ngram | 76.6 | 74.7 | 77.7 | 0 |
| 22 | turso-fts-default | 64.8 | 63.0 | 66.9 | 0 |
| 23 | like | 58.1 | 56.5 | 59.2 | 0 |

Top two, paired per seed: **prefix-typo-anyletter-joined** minus **prefix-typo-anyletter** = +0.36 points on average (seed 1: +0.75, seed 2: +0.37, seed 3: +0.50, seed 4: +0.39, seed 5: +0.25, seed 6: +0.24, seed 7: +0.62, seed 8: +0.00, seed 9: +0.38, seed 10: +0.12, seed 11: +0.24, seed 12: +0.49, seed 13: +0.13, seed 14: +0.13, seed 15: +0.35, seed 16: +0.38, seed 17: +0.12, seed 18: +0.76, seed 19: +0.62, seed 20: +0.38). Seed-to-seed spread (max - min): 2.39 points for the first, 2.64 for the second. The leader does not win on every seed and the gap is within the seed-to-seed spread: the two are tied for this benchmark.

## Mean gain by query type (%)

Gain: 1st 1.0, 2nd 0.7, 3rd 0.5, 4th 0.35, 5th 0.25, else 0, on the adjusted rank in the target's own section. Best of each row in bold.

| query type | weight | n | like | prefix | prefix-ascii | prefix-joined | prefix-typo | prefix-typo-anyletter | prefix-typo-joined | prefix-typo-anyletter-joined | prefix-typo-always | nucleo | prefix-nucleo | trigram | trigram-70 | trigram-80 | turso-fts-default | turso-fts-ngram | turso-fts-prefix | turso-trigram-bm25 | turso-trigram-cut50 | turso-trigram-cut70 | turso-trigram-rerank | turso-trigram-bm25-one-index | turso-trigram-cut50-one-index |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| exact | 10 | 2000 | 98.4 | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | 99.4 | **100.0** | 100.0 | 100.0 | 100.0 | **100.0** | 99.8 | **100.0** | 99.9 | 99.9 | 99.9 | 100.0 | 99.9 | 99.9 |
| lowercase | 10 | 1969 | 98.4 | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | 99.3 | **100.0** | 100.0 | 100.0 | 100.0 | **100.0** | 99.8 | **100.0** | 99.9 | 99.9 | 99.9 | 100.0 | 99.9 | 99.9 |
| uppercase | 3 | 1920 | 98.4 | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | 0.1 | **100.0** | 100.0 | 100.0 | 100.0 | **100.0** | **100.0** | **100.0** | 99.9 | 99.9 | 99.9 | 100.0 | 99.9 | 99.9 |
| no_accents | 8 | 30 | 0.0 | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | 0.0 | 0.0 | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** |
| no_punctuation | 8 | 436 | 5.3 | 86.5 | 86.5 | **100.0** | 86.5 | 86.7 | **100.0** | **100.0** | 86.5 | 99.4 | **100.0** | 98.6 | 98.6 | 98.2 | 85.8 | 86.0 | 86.5 | 99.3 | 99.3 | 99.3 | 98.6 | 99.3 | 99.3 |
| first_word | 5 | 1389 | 73.3 | 84.8 | 84.8 | 84.8 | 84.8 | 84.8 | 84.8 | 84.8 | 84.8 | 79.1 | 84.8 | 80.6 | 80.6 | 80.6 | **86.3** | 82.7 | 84.8 | 79.6 | 79.3 | 77.0 | 80.6 | 79.0 | 78.6 |
| first_8 | 6 | 1495 | 95.3 | **97.2** | **97.2** | **97.2** | **97.2** | **97.2** | **97.2** | **97.2** | **97.2** | 96.3 | **97.2** | 97.1 | 97.1 | 97.1 | 27.0 | 97.0 | **97.2** | 95.3 | 95.0 | 93.4 | 97.1 | 94.8 | 94.5 |
| first_5 | 4 | 1770 | 90.4 | **95.3** | **95.3** | **95.3** | **95.3** | **95.3** | **95.3** | **95.3** | **95.3** | 90.5 | **95.3** | 92.7 | 92.7 | 92.7 | 22.3 | 94.0 | **95.3** | 90.1 | 89.9 | 88.0 | 92.7 | 88.5 | 88.2 |
| first_3 | 2 | 1959 | 67.3 | **85.5** | **85.5** | **85.5** | **85.5** | **85.5** | **85.5** | **85.5** | **85.5** | 75.8 | **85.5** | 80.6 | 80.6 | 80.6 | 20.3 | 82.9 | **85.5** | 79.1 | 78.8 | 77.0 | 80.6 | 77.4 | 77.1 |
| later_word | 3 | 1273 | 89.2 | 89.4 | 89.4 | 89.4 | 89.4 | 89.4 | 89.4 | 89.4 | 89.4 | **91.2** | 89.4 | 90.5 | 90.5 | 90.5 | 90.5 | 88.7 | 89.4 | 89.3 | 89.1 | 87.6 | 90.5 | 88.1 | 87.8 |
| two_words_reversed | 2 | 1379 | 0.3 | 96.6 | 96.6 | 96.5 | 96.6 | 96.6 | 96.5 | 96.5 | 96.6 | 95.9 | 96.6 | **97.3** | **97.3** | **97.3** | 96.8 | 96.4 | 96.6 | 95.6 | 95.3 | 94.1 | **97.3** | 95.1 | 94.7 |
| track_and_artist | 8 | 1000 | 0.0 | 93.3 | 93.3 | 93.3 | 93.3 | 93.3 | 93.3 | 93.3 | 93.3 | 97.1 | 93.3 | **97.2** | **97.2** | **97.2** | 93.9 | 90.9 | 93.3 | 93.0 | 93.0 | 92.3 | **97.2** | 95.3 | 95.3 |
| artist_and_track | 6 | 1000 | 0.2 | 93.3 | 93.3 | 93.3 | 93.3 | 93.3 | 93.3 | 93.3 | 93.3 | 96.8 | 93.3 | **97.0** | **97.0** | **97.0** | 93.8 | 91.0 | 93.3 | 93.1 | 93.0 | 92.4 | **97.0** | 95.3 | 95.3 |
| album_and_artist | 6 | 500 | 0.8 | 98.6 | 98.6 | 98.6 | 98.6 | 98.6 | 98.6 | 98.6 | 98.6 | 97.7 | 98.6 | 98.2 | 98.2 | 98.2 | **99.2** | 96.8 | 98.6 | 97.5 | 97.5 | 97.5 | 98.2 | 97.7 | 97.7 |
| typo_swap | 3 | 1661 | 0.0 | 0.3 | 0.3 | 0.3 | **99.7** | 99.6 | **99.7** | 99.6 | **99.7** | 14.8 | 14.9 | 79.2 | 57.4 | 30.9 | 0.3 | 0.3 | 0.3 | 97.8 | 97.8 | 97.7 | 79.2 | 97.5 | 97.5 |
| typo_missing | 3 | 1661 | 10.2 | 18.9 | 18.9 | 18.9 | 98.7 | 98.6 | 98.7 | 98.6 | 99.1 | 99.3 | 99.0 | 97.6 | 91.6 | 74.9 | 0.0 | 19.1 | 18.9 | **99.5** | **99.5** | **99.5** | 97.6 | 99.4 | 99.4 |
| typo_extra | 3 | 1661 | 0.0 | 0.0 | 0.0 | 0.0 | 99.8 | 99.8 | 99.8 | 99.8 | 99.8 | 11.7 | 11.7 | 100.0 | 97.0 | 82.4 | 0.0 | 0.0 | 0.0 | **100.0** | **100.0** | **100.0** | 100.0 | **100.0** | **100.0** |
| typo_keyboard | 3 | 1658 | 0.0 | 0.0 | 0.0 | 0.0 | **99.6** | **99.6** | **99.6** | **99.6** | **99.6** | 5.4 | 5.4 | 90.3 | 79.0 | 50.8 | 0.0 | 0.1 | 0.0 | 99.6 | 99.6 | 99.5 | 90.3 | 99.5 | 99.5 |
| first_5_with_typo | 2 | 1736 | 5.9 | 9.0 | 9.0 | 9.0 | 69.7 | 69.1 | 69.7 | 69.1 | 70.3 | 39.2 | 38.2 | 54.5 | 34.1 | 24.8 | 0.2 | 8.1 | 9.0 | **72.7** | 71.9 | 68.7 | 54.5 | 70.4 | 69.1 |
| typo_first_letter | 1 | 1887 | 0.0 | 0.0 | 0.0 | 0.0 | 0.0 | 99.0 | 0.0 | 99.0 | 0.0 | 1.0 | 1.0 | 81.3 | 64.3 | 33.0 | 0.0 | 0.2 | 0.0 | **99.1** | 99.0 | 99.0 | 81.3 | 99.0 | 99.0 |
| two_typos | 1 | 635 | 0.0 | 0.0 | 0.0 | 0.0 | 85.2 | 85.2 | 85.2 | 85.2 | 85.2 | 9.8 | 9.8 | 63.9 | 42.5 | 22.0 | 0.0 | 0.0 | 0.0 | **97.6** | 97.6 | 97.4 | 63.9 | 97.6 | 97.5 |
| inside_word | 1 | 1340 | **84.5** | 0.0 | 0.0 | 0.0 | 0.1 | 32.0 | 0.1 | 32.1 | 0.1 | 57.1 | 53.1 | 30.1 | 10.2 | 4.7 | 0.0 | 83.5 | 0.0 | 74.5 | 72.8 | 68.6 | 30.1 | 73.8 | 72.0 |
| absent | 5 | 400 | **100.0** | 99.5 | 99.5 | 99.5 | 95.0 | 95.0 | 95.0 | 95.0 | 95.0 | 88.5 | 88.5 | 75.5 | 93.8 | 96.2 | 99.5 | 99.5 | 99.5 | 0.0 | 0.0 | 0.0 | 75.5 | 0.0 | 0.0 |
| all (weighted) |  | 30759 | 58.1 | 76.6 | 76.6 | 77.0 | 93.2 | 95.0 | 93.6 | 95.3 | 93.2 | 77.4 | 82.5 | 93.0 | 90.5 | 86.3 | 64.8 | 76.6 | 76.6 | 93.4 | 93.3 | 92.6 | 93.0 | 93.3 | 93.2 |

## Found first / in the top 5 (%)

Share of queries where the target is first / within the first 5 of its section (adjusted rank).

| query type | like | prefix | prefix-ascii | prefix-joined | prefix-typo | prefix-typo-anyletter | prefix-typo-joined | prefix-typo-anyletter-joined | prefix-typo-always | nucleo | prefix-nucleo | trigram | trigram-70 | trigram-80 | turso-fts-default | turso-fts-ngram | turso-fts-prefix | turso-trigram-bm25 | turso-trigram-cut50 | turso-trigram-cut70 | turso-trigram-rerank | turso-trigram-bm25-one-index | turso-trigram-cut50-one-index |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| exact | 97.8 / 98.9 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 98.5 / 99.9 | 100.0 / 100.0 | 99.9 / 100.0 | 99.9 / 100.0 | 99.9 / 100.0 | 100.0 / 100.0 | 99.8 / 99.8 | 100.0 / 100.0 | 99.8 / 100.0 | 99.8 / 100.0 | 99.8 / 100.0 | 99.9 / 100.0 | 99.7 / 100.0 | 99.7 / 100.0 |
| lowercase | 97.8 / 98.9 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 98.4 / 99.8 | 100.0 / 100.0 | 99.9 / 100.0 | 99.9 / 100.0 | 99.9 / 100.0 | 100.0 / 100.0 | 99.8 / 99.8 | 100.0 / 100.0 | 99.8 / 100.0 | 99.8 / 100.0 | 99.8 / 100.0 | 99.9 / 100.0 | 99.7 / 99.9 | 99.7 / 99.9 |
| uppercase | 97.8 / 98.9 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 0.1 / 0.1 | 100.0 / 100.0 | 99.9 / 100.0 | 99.9 / 100.0 | 99.9 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 99.8 / 100.0 | 99.8 / 100.0 | 99.8 / 100.0 | 99.9 / 100.0 | 99.8 / 100.0 | 99.8 / 100.0 |
| no_accents | 0.0 / 0.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 0.0 / 0.0 | 0.0 / 0.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 |
| no_punctuation | 4.8 / 5.7 | 86.5 / 86.5 | 86.5 / 86.5 | 100.0 / 100.0 | 86.5 / 86.5 | 86.7 / 86.7 | 100.0 / 100.0 | 100.0 / 100.0 | 86.5 / 86.5 | 99.3 / 99.5 | 100.0 / 100.0 | 98.6 / 98.6 | 98.6 / 98.6 | 98.2 / 98.2 | 85.8 / 85.8 | 86.0 / 86.0 | 86.5 / 86.5 | 99.3 / 99.3 | 99.3 / 99.3 | 99.3 / 99.3 | 98.6 / 98.6 | 99.3 / 99.3 | 99.3 / 99.3 |
| first_word | 61.3 / 82.9 | 74.1 / 93.6 | 74.1 / 93.6 | 74.1 / 93.6 | 74.1 / 93.6 | 74.1 / 93.6 | 74.1 / 93.6 | 74.1 / 93.6 | 74.1 / 93.6 | 67.1 / 88.1 | 74.1 / 93.6 | 69.8 / 89.2 | 69.8 / 89.2 | 69.8 / 89.2 | 75.4 / 95.2 | 72.3 / 91.4 | 74.1 / 93.6 | 67.2 / 89.0 | 67.2 / 88.0 | 67.2 / 84.0 | 69.8 / 89.2 | 66.7 / 88.6 | 66.7 / 87.7 |
| first_8 | 91.2 / 98.1 | 93.6 / 99.7 | 93.6 / 99.7 | 93.6 / 99.7 | 93.6 / 99.7 | 93.6 / 99.7 | 93.6 / 99.7 | 93.6 / 99.7 | 93.6 / 99.7 | 91.0 / 99.7 | 93.6 / 99.7 | 92.4 / 99.9 | 92.4 / 99.9 | 92.4 / 99.9 | 26.2 / 27.4 | 93.4 / 99.5 | 93.6 / 99.7 | 88.1 / 99.7 | 88.1 / 98.9 | 88.1 / 96.3 | 92.4 / 99.9 | 87.6 / 99.7 | 87.6 / 98.8 |
| first_5 | 82.0 / 96.0 | 88.2 / 99.8 | 88.2 / 99.8 | 88.2 / 99.8 | 88.2 / 99.8 | 88.2 / 99.8 | 88.2 / 99.8 | 88.2 / 99.8 | 88.2 / 99.8 | 80.7 / 97.6 | 88.2 / 99.8 | 84.1 / 98.8 | 84.1 / 98.8 | 84.1 / 98.8 | 20.0 / 23.6 | 87.0 / 98.4 | 88.2 / 99.8 | 80.5 / 97.1 | 80.5 / 96.4 | 80.5 / 92.5 | 84.1 / 98.8 | 78.4 / 96.0 | 78.4 / 95.3 |
| first_3 | 52.4 / 79.5 | 72.5 / 95.6 | 72.5 / 95.6 | 72.5 / 95.6 | 72.5 / 95.6 | 72.5 / 95.6 | 72.5 / 95.6 | 72.5 / 95.6 | 72.5 / 95.6 | 59.5 / 88.3 | 72.5 / 95.6 | 67.1 / 91.6 | 67.1 / 91.6 | 67.1 / 91.6 | 15.9 / 24.3 | 70.2 / 92.6 | 72.5 / 95.6 | 64.2 / 90.8 | 64.2 / 89.9 | 64.2 / 86.1 | 67.1 / 91.6 | 62.4 / 89.3 | 62.4 / 88.4 |
| later_word | 79.6 / 96.5 | 79.1 / 97.6 | 79.1 / 97.6 | 79.1 / 97.6 | 79.1 / 97.6 | 79.1 / 97.6 | 79.1 / 97.6 | 79.1 / 97.6 | 79.1 / 97.6 | 81.3 / 98.2 | 79.1 / 97.6 | 81.1 / 97.1 | 81.1 / 97.1 | 81.1 / 97.1 | 80.6 / 97.9 | 78.4 / 97.0 | 79.1 / 97.6 | 79.2 / 96.6 | 79.2 / 96.1 | 79.2 / 93.3 | 81.1 / 97.1 | 77.5 / 95.9 | 77.5 / 95.4 |
| two_words_reversed | 0.2 / 0.3 | 92.4 / 99.7 | 92.4 / 99.7 | 92.2 / 99.7 | 92.4 / 99.7 | 92.4 / 99.7 | 92.2 / 99.7 | 92.2 / 99.7 | 92.4 / 99.7 | 90.8 / 99.6 | 92.4 / 99.7 | 93.5 / 99.9 | 93.5 / 99.9 | 93.5 / 99.9 | 92.9 / 99.7 | 92.2 / 99.6 | 92.4 / 99.7 | 89.1 / 99.7 | 89.1 / 98.8 | 89.1 / 96.9 | 93.5 / 99.9 | 88.4 / 99.6 | 88.4 / 98.7 |
| track_and_artist | 0.0 / 0.0 | 90.1 / 95.9 | 90.1 / 95.9 | 90.1 / 95.9 | 90.1 / 95.9 | 90.1 / 95.9 | 90.1 / 95.9 | 90.1 / 95.9 | 90.1 / 95.9 | 93.5 / 99.5 | 90.1 / 95.9 | 94.4 / 99.3 | 94.4 / 99.3 | 94.4 / 99.3 | 91.0 / 96.0 | 87.3 / 93.7 | 90.1 / 95.9 | 87.3 / 97.9 | 87.3 / 97.7 | 87.3 / 96.0 | 94.4 / 99.3 | 91.0 / 98.7 | 91.0 / 98.7 |
| artist_and_track | 0.2 / 0.2 | 90.3 / 95.9 | 90.3 / 95.9 | 90.3 / 95.9 | 90.3 / 95.9 | 90.3 / 95.9 | 90.3 / 95.9 | 90.3 / 95.9 | 90.2 / 95.9 | 93.3 / 99.4 | 90.3 / 95.9 | 94.1 / 99.1 | 94.1 / 99.1 | 94.1 / 99.1 | 90.8 / 96.0 | 86.9 / 94.1 | 90.3 / 95.9 | 87.5 / 97.8 | 87.5 / 97.5 | 87.5 / 96.0 | 94.1 / 99.1 | 91.4 / 98.4 | 91.4 / 98.4 |
| album_and_artist | 0.8 / 0.8 | 95.8 / 100.0 | 95.8 / 100.0 | 95.8 / 100.0 | 95.8 / 100.0 | 95.8 / 100.0 | 95.8 / 100.0 | 95.8 / 100.0 | 95.8 / 100.0 | 92.4 / 100.0 | 95.8 / 100.0 | 94.8 / 100.0 | 94.8 / 100.0 | 94.8 / 100.0 | 97.2 / 100.0 | 94.0 / 98.2 | 95.8 / 100.0 | 93.8 / 100.0 | 93.8 / 100.0 | 93.8 / 100.0 | 94.8 / 100.0 | 94.6 / 100.0 | 94.6 / 100.0 |
| typo_swap | 0.0 / 0.0 | 0.3 / 0.3 | 0.3 / 0.3 | 0.3 / 0.3 | 99.0 / 100.0 | 99.0 / 100.0 | 99.0 / 100.0 | 99.0 / 100.0 | 99.0 / 100.0 | 14.2 / 15.1 | 14.4 / 15.1 | 79.0 / 79.3 | 57.3 / 57.4 | 30.9 / 30.9 | 0.3 / 0.3 | 0.3 / 0.3 | 0.3 / 0.3 | 96.4 / 98.7 | 96.4 / 98.7 | 96.4 / 98.5 | 79.0 / 79.3 | 95.9 / 98.6 | 95.9 / 98.6 |
| typo_missing | 10.0 / 10.4 | 18.9 / 18.9 | 18.9 / 18.9 | 18.9 / 18.9 | 98.0 / 99.3 | 97.8 / 99.3 | 98.0 / 99.3 | 97.8 / 99.3 | 98.3 / 99.8 | 98.2 / 99.8 | 98.4 / 99.3 | 97.3 / 97.8 | 91.3 / 91.7 | 74.9 / 75.0 | 0.0 / 0.0 | 19.1 / 19.1 | 18.9 / 18.9 | 98.9 / 99.9 | 98.9 / 99.9 | 98.9 / 99.9 | 97.3 / 97.8 | 98.7 / 99.9 | 98.7 / 99.9 |
| typo_extra | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 99.5 / 100.0 | 99.5 / 100.0 | 99.5 / 100.0 | 99.5 / 100.0 | 99.5 / 100.0 | 11.6 / 11.8 | 11.6 / 11.8 | 99.9 / 100.0 | 96.9 / 97.0 | 82.3 / 82.4 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 99.9 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 |
| typo_keyboard | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 99.1 / 100.0 | 99.1 / 100.0 | 99.1 / 100.0 | 99.1 / 100.0 | 99.1 / 100.0 | 5.3 / 5.5 | 5.3 / 5.5 | 90.3 / 90.3 | 79.0 / 79.0 | 50.8 / 50.8 | 0.0 / 0.0 | 0.1 / 0.1 | 0.0 / 0.0 | 99.2 / 99.9 | 99.2 / 99.9 | 99.2 / 99.8 | 90.3 / 90.3 | 98.9 / 99.9 | 98.9 / 99.9 |
| first_5_with_typo | 5.2 / 6.3 | 7.8 / 9.9 | 7.8 / 9.9 | 7.8 / 9.9 | 60.4 / 76.3 | 59.5 / 76.2 | 60.4 / 76.3 | 59.5 / 76.2 | 60.8 / 77.1 | 32.5 / 43.9 | 32.5 / 42.1 | 47.3 / 59.9 | 30.5 / 36.9 | 22.5 / 26.5 | 0.2 / 0.2 | 6.9 / 9.2 | 7.8 / 9.9 | 57.9 / 84.6 | 57.9 / 82.8 | 57.9 / 76.7 | 47.3 / 59.9 | 56.2 / 81.8 | 56.2 / 79.4 |
| typo_first_letter | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 98.2 / 99.6 | 0.0 / 0.0 | 98.2 / 99.6 | 0.0 / 0.0 | 1.0 / 1.0 | 1.0 / 1.0 | 80.2 / 81.8 | 63.6 / 64.6 | 32.9 / 33.1 | 0.0 / 0.0 | 0.2 / 0.2 | 0.0 / 0.0 | 98.1 / 99.7 | 98.1 / 99.6 | 98.1 / 99.4 | 80.2 / 81.8 | 97.8 / 99.6 | 97.8 / 99.6 |
| two_typos | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 84.7 / 85.5 | 84.7 / 85.5 | 84.7 / 85.5 | 84.7 / 85.5 | 84.7 / 85.5 | 9.8 / 9.8 | 9.8 / 9.8 | 63.9 / 63.9 | 42.5 / 42.5 | 22.0 / 22.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 96.5 / 98.6 | 96.5 / 98.4 | 96.5 / 97.8 | 63.9 / 63.9 | 96.2 / 98.4 | 96.2 / 98.3 |
| inside_word | 75.0 / 91.3 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.1 / 0.1 | 26.9 / 35.5 | 0.1 / 0.1 | 27.0 / 35.6 | 0.1 / 0.1 | 38.4 / 73.5 | 36.1 / 67.7 | 25.5 / 33.6 | 8.7 / 11.3 | 4.2 / 5.1 | 0.0 / 0.0 | 73.3 / 90.5 | 0.0 / 0.0 | 58.9 / 86.1 | 58.9 / 82.6 | 58.9 / 74.8 | 25.5 / 33.6 | 58.9 / 84.6 | 58.9 / 81.1 |
| absent | 100.0 / 100.0 | 99.5 / 99.5 | 99.5 / 99.5 | 99.5 / 99.5 | 95.0 / 95.0 | 95.0 / 95.0 | 95.0 / 95.0 | 95.0 / 95.0 | 95.0 / 95.0 | 88.5 / 88.5 | 88.5 / 88.5 | 75.5 / 75.5 | 93.8 / 93.8 | 96.2 / 96.2 | 99.5 / 99.5 | 99.5 / 99.5 | 99.5 / 99.5 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 75.5 / 75.5 | 0.0 / 0.0 | 0.0 / 0.0 |

## Weighted failures (% of the total weight lost)

Per query type, the weight a method lost (weight times one minus gain) as a share of all the weight of the run. A column adds up to 100 minus its overall score; the biggest numbers show where a method loses most.

| query type | like | prefix | prefix-ascii | prefix-joined | prefix-typo | prefix-typo-anyletter | prefix-typo-joined | prefix-typo-anyletter-joined | prefix-typo-always | nucleo | prefix-nucleo | trigram | trigram-70 | trigram-80 | turso-fts-default | turso-fts-ngram | turso-fts-prefix | turso-trigram-bm25 | turso-trigram-cut50 | turso-trigram-cut70 | turso-trigram-rerank | turso-trigram-bm25-one-index | turso-trigram-cut50-one-index |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| exact | 0.25 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.10 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.03 | 0.00 | 0.01 | 0.01 | 0.01 | 0.00 | 0.02 | 0.02 |
| lowercase | 0.25 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.11 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.03 | 0.00 | 0.01 | 0.01 | 0.01 | 0.00 | 0.02 | 0.02 |
| uppercase | 0.07 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 4.46 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| no_accents | 0.19 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.19 | 0.19 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| no_punctuation | 2.56 | 0.37 | 0.37 | 0.00 | 0.37 | 0.36 | 0.00 | 0.00 | 0.37 | 0.02 | 0.00 | 0.04 | 0.04 | 0.05 | 0.38 | 0.38 | 0.37 | 0.02 | 0.02 | 0.02 | 0.04 | 0.02 | 0.02 |
| first_word | 1.44 | 0.82 | 0.82 | 0.82 | 0.82 | 0.82 | 0.82 | 0.82 | 0.82 | 1.13 | 0.82 | 1.04 | 1.04 | 1.04 | 0.74 | 0.93 | 0.82 | 1.10 | 1.12 | 1.24 | 1.04 | 1.13 | 1.15 |
| first_8 | 0.33 | 0.19 | 0.19 | 0.19 | 0.19 | 0.19 | 0.19 | 0.19 | 0.19 | 0.26 | 0.19 | 0.21 | 0.21 | 0.21 | 5.08 | 0.21 | 0.19 | 0.33 | 0.35 | 0.46 | 0.21 | 0.36 | 0.38 |
| first_5 | 0.53 | 0.26 | 0.26 | 0.26 | 0.26 | 0.26 | 0.26 | 0.26 | 0.26 | 0.52 | 0.26 | 0.40 | 0.40 | 0.40 | 4.27 | 0.33 | 0.26 | 0.54 | 0.56 | 0.66 | 0.40 | 0.63 | 0.65 |
| first_3 | 0.99 | 0.44 | 0.44 | 0.44 | 0.44 | 0.44 | 0.44 | 0.44 | 0.44 | 0.74 | 0.44 | 0.59 | 0.59 | 0.59 | 2.42 | 0.52 | 0.44 | 0.64 | 0.64 | 0.70 | 0.59 | 0.69 | 0.70 |
| later_word | 0.32 | 0.32 | 0.32 | 0.32 | 0.32 | 0.32 | 0.32 | 0.32 | 0.32 | 0.26 | 0.32 | 0.28 | 0.28 | 0.28 | 0.28 | 0.33 | 0.32 | 0.32 | 0.32 | 0.37 | 0.28 | 0.35 | 0.36 |
| two_words_reversed | 2.13 | 0.07 | 0.07 | 0.07 | 0.07 | 0.07 | 0.07 | 0.07 | 0.07 | 0.09 | 0.07 | 0.06 | 0.06 | 0.06 | 0.07 | 0.08 | 0.07 | 0.09 | 0.10 | 0.13 | 0.06 | 0.11 | 0.11 |
| track_and_artist | 6.21 | 0.42 | 0.42 | 0.42 | 0.42 | 0.42 | 0.42 | 0.42 | 0.42 | 0.18 | 0.42 | 0.18 | 0.18 | 0.18 | 0.38 | 0.57 | 0.42 | 0.43 | 0.43 | 0.48 | 0.18 | 0.29 | 0.29 |
| artist_and_track | 4.64 | 0.31 | 0.31 | 0.31 | 0.31 | 0.31 | 0.31 | 0.31 | 0.31 | 0.15 | 0.31 | 0.14 | 0.14 | 0.14 | 0.29 | 0.42 | 0.31 | 0.32 | 0.32 | 0.35 | 0.14 | 0.22 | 0.22 |
| album_and_artist | 2.31 | 0.03 | 0.03 | 0.03 | 0.03 | 0.03 | 0.03 | 0.03 | 0.03 | 0.05 | 0.03 | 0.04 | 0.04 | 0.04 | 0.02 | 0.07 | 0.03 | 0.06 | 0.06 | 0.06 | 0.04 | 0.05 | 0.05 |
| typo_swap | 3.87 | 3.85 | 3.85 | 3.85 | 0.01 | 0.01 | 0.01 | 0.01 | 0.01 | 3.29 | 3.29 | 0.80 | 1.65 | 2.67 | 3.85 | 3.85 | 3.85 | 0.08 | 0.08 | 0.09 | 0.80 | 0.10 | 0.10 |
| typo_missing | 3.47 | 3.13 | 3.13 | 3.13 | 0.05 | 0.05 | 0.05 | 0.05 | 0.04 | 0.03 | 0.04 | 0.09 | 0.33 | 0.97 | 3.87 | 3.13 | 3.13 | 0.02 | 0.02 | 0.02 | 0.09 | 0.02 | 0.02 |
| typo_extra | 3.87 | 3.87 | 3.87 | 3.87 | 0.01 | 0.01 | 0.01 | 0.01 | 0.01 | 3.41 | 3.41 | 0.00 | 0.12 | 0.68 | 3.87 | 3.87 | 3.87 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 |
| typo_keyboard | 3.86 | 3.86 | 3.86 | 3.86 | 0.01 | 0.01 | 0.01 | 0.01 | 0.01 | 3.65 | 3.65 | 0.37 | 0.81 | 1.90 | 3.86 | 3.86 | 3.86 | 0.01 | 0.01 | 0.02 | 0.37 | 0.02 | 0.02 |
| first_5_with_typo | 2.54 | 2.45 | 2.45 | 2.45 | 0.82 | 0.83 | 0.82 | 0.83 | 0.80 | 1.64 | 1.66 | 1.23 | 1.77 | 2.02 | 2.69 | 2.48 | 2.45 | 0.74 | 0.76 | 0.84 | 1.23 | 0.80 | 0.83 |
| typo_first_letter | 1.46 | 1.46 | 1.46 | 1.46 | 1.46 | 0.01 | 1.46 | 0.01 | 1.46 | 1.45 | 1.45 | 0.27 | 0.52 | 0.98 | 1.46 | 1.46 | 1.46 | 0.01 | 0.01 | 0.02 | 0.27 | 0.01 | 0.02 |
| two_typos | 0.49 | 0.49 | 0.49 | 0.49 | 0.07 | 0.07 | 0.07 | 0.07 | 0.07 | 0.44 | 0.44 | 0.18 | 0.28 | 0.38 | 0.49 | 0.49 | 0.49 | 0.01 | 0.01 | 0.01 | 0.18 | 0.01 | 0.01 |
| inside_word | 0.16 | 1.04 | 1.04 | 1.04 | 1.04 | 0.71 | 1.04 | 0.71 | 1.04 | 0.45 | 0.49 | 0.73 | 0.93 | 0.99 | 1.04 | 0.17 | 1.04 | 0.26 | 0.28 | 0.33 | 0.73 | 0.27 | 0.29 |
| absent | 0.00 | 0.01 | 0.01 | 0.01 | 0.08 | 0.08 | 0.08 | 0.08 | 0.08 | 0.18 | 0.18 | 0.38 | 0.10 | 0.06 | 0.01 | 0.01 | 0.01 | 1.55 | 1.55 | 1.55 | 0.38 | 1.55 | 1.55 |
| **total lost** | 41.92 | 23.39 | 23.39 | 23.03 | 6.78 | 5.02 | 6.42 | 4.66 | 6.75 | 22.59 | 17.47 | 7.04 | 9.50 | 13.65 | 35.25 | 23.40 | 23.39 | 6.57 | 6.69 | 7.36 | 7.04 | 6.68 | 6.81 |

## Speed and footprint

| method | prepare ms | mean us/query | p95 us | max us | footprint |
|---|---|---|---|---|---|
| like | 0.6 | 27 | 43 | 122 | 82 KB (memory) |
| prefix | 2.2 | 13 | 27 | 293 | 216 KB (memory) |
| prefix-ascii | 2.2 | 13 | 27 | 313 | 216 KB (memory) |
| prefix-joined | 2.2 | 14 | 27 | 313 | 219 KB (memory) |
| prefix-typo | 1.9 | 25 | 69 | 1395 | 216 KB (memory) |
| prefix-typo-anyletter | 1.9 | 89 | 342 | 1082 | 216 KB (memory) |
| prefix-typo-joined | 2.5 | 26 | 72 | 251 | 219 KB (memory) |
| prefix-typo-anyletter-joined | 2.3 | 91 | 348 | 1255 | 219 KB (memory) |
| prefix-typo-always | 2.0 | 26 | 59 | 322 | 216 KB (memory) |
| nucleo | 0.7 | 35 | 61 | 339 | 39 KB (memory) |
| prefix-nucleo | 2.6 | 29 | 72 | 153 | 255 KB (memory) |
| trigram | 1.9 | 83 | 153 | 471 | 324 KB (memory) |
| trigram-70 | 1.9 | 82 | 153 | 303 | 324 KB (memory) |
| trigram-80 | 2.0 | 82 | 153 | 339 | 324 KB (memory) |
| turso-fts-default | 27.3 | 92 | 152 | 765 | 181 KB (disk) |
| turso-fts-ngram | 34.1 | 152 | 269 | 2811 | 379 KB (disk) |
| turso-fts-prefix | 30.1 | 107 | 166 | 1206 | 408 KB (disk) |
| turso-trigram-bm25 | 27.7 | 283 | 456 | 1608 | 301 KB (disk) |
| turso-trigram-cut50 | 25.3 | 289 | 471 | 1194 | 301 KB (disk) |
| turso-trigram-cut70 | 27.1 | 293 | 477 | 1654 | 301 KB (disk) |
| turso-trigram-rerank | 26.0 | 1040 | 1831 | 2685 | 301 KB (disk) |
| turso-trigram-bm25-one-index | 20.5 | 582 | 1012 | 2173 | 260 KB (disk) |
| turso-trigram-cut50-one-index | 18.6 | 581 | 1014 | 1934 | 260 KB (disk) |

## Worst failures by method

The 10 queries that lost the most weight, with what the method showed first in the target's section.

### like

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | exact | 10.0 | Home | track Home | rank 12 | Above All - HOME |
| 1 | lowercase | 10.0 | home | track Home | rank 12 | Above All - HOME |
| 1 | exact | 10.0 | Silent Shout | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | lowercase | 10.0 | silent shout | track Silent Shout | rank 8 | Forest Families - The Knife |
| 2 | exact | 10.0 | The Information | track The Information | rank 13 | 1000 BPM - Beck |
| 2 | lowercase | 10.0 | the information | track The Information | rank 13 | 1000 BPM - Beck |
| 4 | exact | 10.0 | Protection | track Protection | rank 6 | Better Things - Massive Attack |
| 4 | lowercase | 10.0 | protection | track Protection | rank 6 | Better Things - Massive Attack |
| 6 | exact | 10.0 | Mezzanine | track Mezzanine | rank 9 | Angel - Massive Attack |
| 6 | lowercase | 10.0 | mezzanine | track Mezzanine | rank 9 | Angel - Massive Attack |

### prefix

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | no_punctuation | 8.0 | La Femme d Argent | track La Femme d'Argent | not found | (nothing) |
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | no_punctuation | 8.0 | Don t Worry | track Don’t Worry | not found | (nothing) |
| 1 | no_punctuation | 8.0 | If I m Wrong | track If I'm Wrong | not found | (nothing) |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | no_punctuation | 8.0 | ET Feat Kanye West | track E.T. Feat. Kanye West | not found | (nothing) |
| 1 | no_punctuation | 8.0 | Last Friday Night TGIF Feat Missy Elliott | track Last Friday Night [T.G.I.F.] Feat. Missy Elliott | not found | (nothing) |
| 1 | no_punctuation | 8.0 | I m a Lady | track I'm a Lady | not found | (nothing) |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 1 | no_punctuation | 8.0 | 10000 Hz Legend | album 10,000 Hz Legend | not found | (nothing) |

### prefix-ascii

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | no_punctuation | 8.0 | La Femme d Argent | track La Femme d'Argent | not found | (nothing) |
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | no_punctuation | 8.0 | Don t Worry | track Don’t Worry | not found | (nothing) |
| 1 | no_punctuation | 8.0 | If I m Wrong | track If I'm Wrong | not found | (nothing) |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | no_punctuation | 8.0 | ET Feat Kanye West | track E.T. Feat. Kanye West | not found | (nothing) |
| 1 | no_punctuation | 8.0 | Last Friday Night TGIF Feat Missy Elliott | track Last Friday Night [T.G.I.F.] Feat. Missy Elliott | not found | (nothing) |
| 1 | no_punctuation | 8.0 | I m a Lady | track I'm a Lady | not found | (nothing) |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 1 | no_punctuation | 8.0 | 10000 Hz Legend | album 10,000 Hz Legend | not found | (nothing) |

### prefix-joined

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 2 | track_and_artist | 8.0 | The Beck | track The Information | rank 13 | 1000 BPM - Beck |
| 2 | track_and_artist | 8.0 | The Knife | track The Captain | rank 10 | Forest Families - The Knife |
| 3 | track_and_artist | 8.0 | The No | track The Clod Full Album Track | rank 30 | Now And Then - Archive |
| 3 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 4 | track_and_artist | 8.0 | Protection Massive | track Protection | rank 6 | Better Things - Massive Attack |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 31 | Now And Then - Archive |
| 4 | track_and_artist | 8.0 | The One Katy | track The One That Got Away [Acoustic] | rank 14 | Fingerprints - Katy Perry |

### prefix-typo

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | no_punctuation | 8.0 | La Femme d Argent | track La Femme d'Argent | not found | (nothing) |
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | no_punctuation | 8.0 | Don t Worry | track Don’t Worry | not found | (nothing) |
| 1 | no_punctuation | 8.0 | If I m Wrong | track If I'm Wrong | not found | (nothing) |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | no_punctuation | 8.0 | ET Feat Kanye West | track E.T. Feat. Kanye West | not found | (nothing) |
| 1 | no_punctuation | 8.0 | Last Friday Night TGIF Feat Missy Elliott | track Last Friday Night [T.G.I.F.] Feat. Missy Elliott | not found | (nothing) |
| 1 | no_punctuation | 8.0 | I m a Lady | track I'm a Lady | not found | (nothing) |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 1 | no_punctuation | 8.0 | 10000 Hz Legend | album 10,000 Hz Legend | not found | (nothing) |

### prefix-typo-anyletter

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | no_punctuation | 8.0 | Don t Worry | track Don’t Worry | not found | (nothing) |
| 1 | no_punctuation | 8.0 | If I m Wrong | track If I'm Wrong | not found | (nothing) |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | no_punctuation | 8.0 | ET Feat Kanye West | track E.T. Feat. Kanye West | not found | (nothing) |
| 1 | no_punctuation | 8.0 | Last Friday Night TGIF Feat Missy Elliott | track Last Friday Night [T.G.I.F.] Feat. Missy Elliott | not found | (nothing) |
| 1 | no_punctuation | 8.0 | I m a Lady | track I'm a Lady | not found | (nothing) |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 1 | no_punctuation | 8.0 | 10000 Hz Legend | album 10,000 Hz Legend | not found | (nothing) |
| 2 | track_and_artist | 8.0 | The Beck | track The Information | rank 13 | 1000 BPM - Beck |

### prefix-typo-joined

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 2 | track_and_artist | 8.0 | The Beck | track The Information | rank 13 | 1000 BPM - Beck |
| 2 | track_and_artist | 8.0 | The Knife | track The Captain | rank 10 | Forest Families - The Knife |
| 3 | track_and_artist | 8.0 | The No | track The Clod Full Album Track | rank 30 | Now And Then - Archive |
| 3 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 4 | track_and_artist | 8.0 | Protection Massive | track Protection | rank 6 | Better Things - Massive Attack |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 31 | Now And Then - Archive |
| 4 | track_and_artist | 8.0 | The One Katy | track The One That Got Away [Acoustic] | rank 14 | Fingerprints - Katy Perry |

### prefix-typo-anyletter-joined

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 2 | track_and_artist | 8.0 | The Beck | track The Information | rank 13 | 1000 BPM - Beck |
| 2 | track_and_artist | 8.0 | The Knife | track The Captain | rank 10 | Forest Families - The Knife |
| 3 | track_and_artist | 8.0 | The No | track The Clod Full Album Track | rank 30 | Now And Then - Archive |
| 3 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 4 | track_and_artist | 8.0 | Protection Massive | track Protection | rank 6 | Better Things - Massive Attack |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 31 | Now And Then - Archive |
| 4 | track_and_artist | 8.0 | The One Katy | track The One That Got Away [Acoustic] | rank 14 | Fingerprints - Katy Perry |

### prefix-typo-always

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | no_punctuation | 8.0 | La Femme d Argent | track La Femme d'Argent | not found | (nothing) |
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | no_punctuation | 8.0 | Don t Worry | track Don’t Worry | not found | (nothing) |
| 1 | no_punctuation | 8.0 | If I m Wrong | track If I'm Wrong | not found | (nothing) |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | no_punctuation | 8.0 | ET Feat Kanye West | track E.T. Feat. Kanye West | not found | (nothing) |
| 1 | no_punctuation | 8.0 | Last Friday Night TGIF Feat Missy Elliott | track Last Friday Night [T.G.I.F.] Feat. Missy Elliott | not found | (nothing) |
| 1 | no_punctuation | 8.0 | I m a Lady | track I'm a Lady | not found | (nothing) |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 1 | no_punctuation | 8.0 | 10000 Hz Legend | album 10,000 Hz Legend | not found | (nothing) |

### nucleo

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | lowercase | 10.0 | home | track Home | rank 12 | Above All - HOME |
| 5 | exact | 10.0 | Na Na Na | track Na Na Na | rank 9 | 21 Questions (feat. Nate Dogg) - 50 Cent |
| 5 | lowercase | 10.0 | na na na | track Na Na Na | rank 9 | 21 Questions (feat. Nate Dogg) - 50 Cent |
| 7 | exact | 10.0 | B | track B | rank 116 | Back Down - 50 Cent |
| 7 | lowercase | 10.0 | b | track B | rank 114 | Back Down - 50 Cent |
| 16 | exact | 10.0 | Na Na Na | track Na Na Na | rank 9 | 21 Questions (feat. Nate Dogg) - 50 Cent |
| 16 | lowercase | 10.0 | na na na | track Na Na Na | rank 9 | 21 Questions (feat. Nate Dogg) - 50 Cent |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 2 | track_and_artist | 8.0 | The Knife | track The Captain | rank 10 | Forest Families - The Knife |
| 3 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |

### prefix-nucleo

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 2 | track_and_artist | 8.0 | The Beck | track The Information | rank 13 | 1000 BPM - Beck |
| 2 | track_and_artist | 8.0 | The Knife | track The Captain | rank 10 | Forest Families - The Knife |
| 3 | track_and_artist | 8.0 | The No | track The Clod Full Album Track | rank 30 | Now And Then - Archive |
| 3 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 4 | track_and_artist | 8.0 | Protection Massive | track Protection | rank 6 | Better Things - Massive Attack |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 31 | Now And Then - Archive |
| 4 | track_and_artist | 8.0 | The One Katy | track The One That Got Away [Acoustic] | rank 14 | Fingerprints - Katy Perry |

### trigram

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 2 | no_punctuation | 8.0 | OKKO | album OK:KO | not found | (nothing) |
| 3 | no_punctuation | 8.0 | PIMP | track P.I.M.P. | not found | (nothing) |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 6 | Now And Then - Archive |
| 6 | track_and_artist | 8.0 | I Radiohead | track I Will (Los Angeles Version)Jo Whiley Show  ... | rank 10 | Idioteque - Radiohead |
| 6 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" III. 1934 - Gra... | rank 7 | String Quartet No.3 "Mishima" VI. Mishima/Clo... |
| 7 | track_and_artist | 8.0 | B No | track B | rank 8 | No Bold Villain - Timber Timbre |
| 7 | no_punctuation | 8.0 | HSKT | track H.S.K.T. | not found | (nothing) |
| 14 | track_and_artist | 8.0 | A Massive | track A Prayer For England | rank 15 | Five Man Army - Massive Attack |
| 15 | track_and_artist | 8.0 | I Radiohead | track I Am A Wicked Child | rank 6 | Idioteque - Radiohead |
| 15 | no_punctuation | 8.0 | ET | track E.T. | not found | (nothing) |

### trigram-70

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 2 | no_punctuation | 8.0 | OKKO | album OK:KO | not found | (nothing) |
| 3 | no_punctuation | 8.0 | PIMP | track P.I.M.P. | not found | (nothing) |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 6 | Now And Then - Archive |
| 6 | track_and_artist | 8.0 | I Radiohead | track I Will (Los Angeles Version)Jo Whiley Show  ... | rank 10 | Idioteque - Radiohead |
| 6 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" III. 1934 - Gra... | rank 7 | String Quartet No.3 "Mishima" VI. Mishima/Clo... |
| 7 | track_and_artist | 8.0 | B No | track B | rank 8 | No Bold Villain - Timber Timbre |
| 7 | no_punctuation | 8.0 | HSKT | track H.S.K.T. | not found | (nothing) |
| 14 | track_and_artist | 8.0 | A Massive | track A Prayer For England | rank 15 | Five Man Army - Massive Attack |
| 15 | track_and_artist | 8.0 | I Radiohead | track I Am A Wicked Child | rank 6 | Idioteque - Radiohead |
| 15 | no_punctuation | 8.0 | ET | track E.T. | not found | (nothing) |

### trigram-80

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 2 | no_punctuation | 8.0 | OKKO | album OK:KO | not found | (nothing) |
| 3 | no_punctuation | 8.0 | PIMP | track P.I.M.P. | not found | (nothing) |
| 4 | no_punctuation | 8.0 | 225 Live at Earls Court London 261103 | track 2+2=5 (Live at Earls Court, London, 26/11/03) | not found | (nothing) |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 6 | Now And Then - Archive |
| 6 | track_and_artist | 8.0 | I Radiohead | track I Will (Los Angeles Version)Jo Whiley Show  ... | rank 10 | Idioteque - Radiohead |
| 6 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" III. 1934 - Gra... | rank 7 | String Quartet No.3 "Mishima" VI. Mishima/Clo... |
| 7 | track_and_artist | 8.0 | B No | track B | rank 8 | No Bold Villain - Timber Timbre |
| 7 | no_punctuation | 8.0 | HSKT | track H.S.K.T. | not found | (nothing) |
| 14 | track_and_artist | 8.0 | A Massive | track A Prayer For England | rank 15 | Five Man Army - Massive Attack |
| 15 | track_and_artist | 8.0 | I Radiohead | track I Am A Wicked Child | rank 6 | Idioteque - Radiohead |

### turso-fts-default

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | no_accents | 8.0 | Decollage | track Décollage | not found | (nothing) |
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | no_punctuation | 8.0 | The Riots Gone | track The Riot's Gone | not found | (nothing) |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | no_punctuation | 8.0 | ET Feat Kanye West | track E.T. Feat. Kanye West | not found | (nothing) |
| 1 | no_punctuation | 8.0 | Last Friday Night TGIF Feat Missy Elliott | track Last Friday Night [T.G.I.F.] Feat. Missy Elliott | not found | (nothing) |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 1 | no_punctuation | 8.0 | 10000 Hz Legend | album 10,000 Hz Legend | not found | (nothing) |
| 2 | track_and_artist | 8.0 | The Beck | track The Information | rank 13 | 1000 BPM - Beck |
| 2 | no_punctuation | 8.0 | Everythings Alright | track Everything's Alright | not found | (nothing) |

### turso-fts-ngram

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 3 | exact | 10.0 | P.I.M.P. | track P.I.M.P. | not found | (nothing) |
| 3 | lowercase | 10.0 | p.i.m.p. | track P.I.M.P. | not found | (nothing) |
| 7 | exact | 10.0 | B | track B | not found | (nothing) |
| 7 | lowercase | 10.0 | b | track B | not found | (nothing) |
| 7 | exact | 10.0 | H.S.K.T. | track H.S.K.T. | not found | (nothing) |
| 7 | lowercase | 10.0 | h.s.k.t. | track H.S.K.T. | not found | (nothing) |
| 15 | exact | 10.0 | E.T. | track E.T. | not found | (nothing) |
| 15 | lowercase | 10.0 | e.t. | track E.T. | not found | (nothing) |
| 1 | no_accents | 8.0 | Decollage | track Décollage | not found | (nothing) |
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |

### turso-fts-prefix

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | no_punctuation | 8.0 | La Femme d Argent | track La Femme d'Argent | not found | (nothing) |
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 13 | Astronomic Club - Air |
| 1 | no_punctuation | 8.0 | Don t Worry | track Don’t Worry | not found | (nothing) |
| 1 | no_punctuation | 8.0 | If I m Wrong | track If I'm Wrong | not found | (nothing) |
| 1 | track_and_artist | 8.0 | Silent Knife | track Silent Shout | rank 8 | Forest Families - The Knife |
| 1 | no_punctuation | 8.0 | ET Feat Kanye West | track E.T. Feat. Kanye West | not found | (nothing) |
| 1 | no_punctuation | 8.0 | Last Friday Night TGIF Feat Missy Elliott | track Last Friday Night [T.G.I.F.] Feat. Missy Elliott | not found | (nothing) |
| 1 | no_punctuation | 8.0 | I m a Lady | track I'm a Lady | not found | (nothing) |
| 1 | track_and_artist | 8.0 | String Quartet Philip | track String Quartet No.3 "Mishima" VI. Mishima/Clo... | rank 6 | String Quartet No.3 "Mishima" I. 1957 - Award... |
| 1 | no_punctuation | 8.0 | 10000 Hz Legend | album 10,000 Hz Legend | not found | (nothing) |

### turso-trigram-bm25

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 6 | Atlas Air - Massive Attack |
| 2 | track_and_artist | 8.0 | 2 Drake | track 2 Hard 4 The Radio | rank 6 | Make Them Cry - Drake |
| 3 | no_punctuation | 8.0 | PIMP | track P.I.M.P. | rank 16 | Piany Pianino - Thylacine |
| 3 | track_and_artist | 8.0 | The No | track The Clod Full Album Track | rank 10 | Now And Then - Archive |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 6 | Now And Then - Archive |
| 6 | track_and_artist | 8.0 | I Radiohead | track I Will (Los Angeles Version)Jo Whiley Show  ... | rank 39 | Radio #1 - Air |
| 6 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" III. 1934 - Gra... | rank 7 | String Quartet No.3 "Mishima" VI. Mishima/Clo... |
| 7 | track_and_artist | 8.0 | B No | track B | rank 18 | Nosebleed - HOME |
| 7 | track_and_artist | 8.0 | The CHVRCHES | track The Mother We Share | rank 7 | Make Them Gold - CHVRCHES |
| 7 | track_and_artist | 8.0 | Go Santigold | track Go! | rank 7 | Say Aha - Santigold |

### turso-trigram-cut50

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | rank 6 | Atlas Air - Massive Attack |
| 2 | track_and_artist | 8.0 | 2 Drake | track 2 Hard 4 The Radio | rank 6 | Make Them Cry - Drake |
| 3 | no_punctuation | 8.0 | PIMP | track P.I.M.P. | not found | Piany Pianino - Thylacine |
| 3 | track_and_artist | 8.0 | The No | track The Clod Full Album Track | rank 10 | Now And Then - Archive |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 6 | Now And Then - Archive |
| 6 | track_and_artist | 8.0 | I Radiohead | track I Will (Los Angeles Version)Jo Whiley Show  ... | not found | Radio #1 - Air |
| 6 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" III. 1934 - Gra... | rank 7 | String Quartet No.3 "Mishima" VI. Mishima/Clo... |
| 7 | track_and_artist | 8.0 | B No | track B | rank 18 | Nosebleed - HOME |
| 7 | track_and_artist | 8.0 | The CHVRCHES | track The Mother We Share | rank 7 | Make Them Gold - CHVRCHES |
| 7 | track_and_artist | 8.0 | Go Santigold | track Go! | rank 7 | Say Aha - Santigold |

### turso-trigram-cut70

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | track_and_artist | 8.0 | La Air | track La Femme d'Argent | not found | Atlas Air - Massive Attack |
| 1 | track_and_artist | 8.0 | If HOME | track If I'm Wrong | not found | Home - LCD Soundsystem |
| 2 | track_and_artist | 8.0 | 2 Drake | track 2 Hard 4 The Radio | rank 6 | Make Them Cry - Drake |
| 2 | track_and_artist | 8.0 | The Mother CHVRCHES | track The Mother We Share (We Were Promised Jetpack... | not found | The Mother We Share - CHVRCHES |
| 3 | no_punctuation | 8.0 | PIMP | track P.I.M.P. | not found | Piany Pianino - Thylacine |
| 3 | track_and_artist | 8.0 | The No | track The Clod Full Album Track | not found | Now And Then - Archive |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 6 | Now And Then - Archive |
| 4 | track_and_artist | 8.0 | The One Katy | track The One That Got Away [Acoustic] | not found | One Of The Boys - Katy Perry |
| 4 | track_and_artist | 8.0 | Blood 50 | track Blood Hound (feat. Young Buck) | not found | Bloodflood - Alt-J |
| 6 | track_and_artist | 8.0 | I Bring | track I Apologize if you Feel Something | not found | Burning Bridges - Drake |

### turso-trigram-rerank

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 2 | no_punctuation | 8.0 | OKKO | album OK:KO | not found | (nothing) |
| 3 | no_punctuation | 8.0 | PIMP | track P.I.M.P. | not found | (nothing) |
| 4 | track_and_artist | 8.0 | The No | track The Human, the Hole and the Mountain | rank 6 | Now And Then - Archive |
| 6 | track_and_artist | 8.0 | I Radiohead | track I Will (Los Angeles Version)Jo Whiley Show  ... | rank 10 | Idioteque - Radiohead |
| 6 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" III. 1934 - Gra... | rank 7 | String Quartet No.3 "Mishima" VI. Mishima/Clo... |
| 7 | track_and_artist | 8.0 | B No | track B | rank 8 | No Bold Villain - Timber Timbre |
| 7 | no_punctuation | 8.0 | HSKT | track H.S.K.T. | not found | (nothing) |
| 14 | track_and_artist | 8.0 | A Massive | track A Prayer For England | rank 15 | Five Man Army - Massive Attack |
| 15 | track_and_artist | 8.0 | I Radiohead | track I Am A Wicked Child | rank 6 | Idioteque - Radiohead |
| 15 | no_punctuation | 8.0 | ET | track E.T. | not found | (nothing) |

### turso-trigram-bm25-one-index

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 7 | exact | 10.0 | B | track B | rank 13 | 1000 BPM - Beck |
| 7 | lowercase | 10.0 | b | track B | rank 13 | 1000 BPM - Beck |
| 3 | no_punctuation | 8.0 | PIMP | track P.I.M.P. | rank 18 | Piany Pianino - Thylacine |
| 3 | track_and_artist | 8.0 | The No | track The Clod Full Album Track | rank 12 | NOW I SEE THE LIGHT - toe |
| 6 | track_and_artist | 8.0 | I Radiohead | track I Will (Los Angeles Version)Jo Whiley Show  ... | rank 27 | Idioteque - Radiohead |
| 6 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" III. 1934 - Gra... | rank 7 | String Quartet No.3 "Mishima" VI. Mishima/Clo... |
| 7 | track_and_artist | 8.0 | B No | track B | rank 6 | Nosebleed - HOME |
| 7 | track_and_artist | 8.0 | Go Santigold | track Go! | rank 15 | Say Aha - Santigold |
| 7 | no_punctuation | 8.0 | HSKT | track H.S.K.T. | rank 38 | Heavy Metal - Bring Me the Horizon |
| 11 | track_and_artist | 8.0 | Go Santigold | track Go! | rank 15 | Say Aha - Santigold |

### turso-trigram-cut50-one-index

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 7 | exact | 10.0 | B | track B | rank 13 | 1000 BPM - Beck |
| 7 | lowercase | 10.0 | b | track B | rank 13 | 1000 BPM - Beck |
| 3 | no_punctuation | 8.0 | PIMP | track P.I.M.P. | not found | Piany Pianino - Thylacine |
| 3 | track_and_artist | 8.0 | The No | track The Clod Full Album Track | rank 12 | NOW I SEE THE LIGHT - toe |
| 6 | track_and_artist | 8.0 | I Radiohead | track I Will (Los Angeles Version)Jo Whiley Show  ... | rank 27 | Idioteque - Radiohead |
| 6 | track_and_artist | 8.0 | String Philip | track String Quartet No.3 "Mishima" III. 1934 - Gra... | rank 7 | String Quartet No.3 "Mishima" VI. Mishima/Clo... |
| 7 | track_and_artist | 8.0 | B No | track B | rank 6 | Nosebleed - HOME |
| 7 | track_and_artist | 8.0 | Go Santigold | track Go! | rank 15 | Say Aha - Santigold |
| 7 | no_punctuation | 8.0 | HSKT | track H.S.K.T. | rank 38 | Heavy Metal - Bring Me the Horizon |
| 11 | track_and_artist | 8.0 | Go Santigold | track Go! | rank 15 | Say Aha - Santigold |

## Absent names

Names not in the library; success is showing nothing. Gain 1 when nothing is shown, else 0.

| method | queries | wrongly shown | % wrong | items shown | examples |
|---|---|---|---|---|---|
| like | 400 | 0 | 0.0 | 0 |  |
| prefix | 400 | 2 | 0.5 | 2 | Get Down -> track: Back Down - 50 Cent; Get Down -> track: Back Down - 50 Cent |
| prefix-ascii | 400 | 2 | 0.5 | 2 | Get Down -> track: Back Down - 50 Cent; Get Down -> track: Back Down - 50 Cent |
| prefix-joined | 400 | 2 | 0.5 | 2 | Get Down -> track: Back Down - 50 Cent; Get Down -> track: Back Down - 50 Cent |
| prefix-typo | 400 | 20 | 5.0 | 172 | Sade -> album: Sad Songs for Dirty Lovers ( Remaster)...; Toto -> track: Tomorrow Never Knows - The Beatles; Sting -> artist: The String Quartet Tribute to Radiohead |
| prefix-typo-anyletter | 400 | 20 | 5.0 | 190 | Sade -> artist: Philip Glass; Ulster Orchestra, Takuo...; Toto -> track: Motorcade - Beck; Sting -> artist: The String Quartet Tribute to Radiohead |
| prefix-typo-joined | 400 | 20 | 5.0 | 172 | Sade -> album: Sad Songs for Dirty Lovers ( Remaster)...; Toto -> track: Tomorrow Never Knows - The Beatles; Sting -> artist: The String Quartet Tribute to Radiohead |
| prefix-typo-anyletter-joined | 400 | 20 | 5.0 | 190 | Sade -> artist: Philip Glass; Ulster Orchestra, Takuo...; Toto -> track: Motorcade - Beck; Sting -> artist: The String Quartet Tribute to Radiohead |
| prefix-typo-always | 400 | 20 | 5.0 | 176 | Sade -> album: Sad Songs for Dirty Lovers ( Remaster)...; Toto -> track: Tomorrow Never Knows - The Beatles; Sting -> artist: The String Quartet Tribute to Radiohead |
| nucleo | 400 | 46 | 11.5 | 428 | Santana -> album: Sad Songs for Dirty Lovers ( Remaster)...; Sade -> artist: Santigold feat. Karen O; Toto -> artist: Philip Glass; Ulster Orchestra, Takuo... |
| prefix-nucleo | 400 | 46 | 11.5 | 428 | Santana -> album: Sad Songs for Dirty Lovers ( Remaster)...; Sade -> artist: Santigold feat. Karen O; Toto -> artist: Philip Glass; Ulster Orchestra, Takuo... |
| trigram | 400 | 98 | 24.5 | 416 | Empty Sky -> track: Empty Threat - CHVRCHES; Santana -> artist: Romane Santarelli; Sade -> album: Sad Songs for Dirty Lovers ( Remaster)... |
| trigram-70 | 400 | 25 | 6.2 | 117 | Santana -> artist: Romane Santarelli; Sade -> album: Sad Songs for Dirty Lovers ( Remaster)...; Sting -> album: Into Dust (Still Falling) - Four Tet |
| trigram-80 | 400 | 15 | 3.8 | 23 | Sting -> album: Into Dust (Still Falling) - Four Tet; Sting -> album: Into Dust (Still Falling) - Four Tet; Mack the Knife -> track: Marble House - The Knife |
| turso-fts-default | 400 | 2 | 0.5 | 2 | Get Down -> track: Back Down - 50 Cent; Get Down -> track: Back Down - 50 Cent |
| turso-fts-ngram | 400 | 2 | 0.5 | 2 | Get Down -> track: Back Down - 50 Cent; Get Down -> track: Back Down - 50 Cent |
| turso-fts-prefix | 400 | 2 | 0.5 | 2 | Get Down -> track: Back Down - 50 Cent; Get Down -> track: Back Down - 50 Cent |
| turso-trigram-bm25 | 400 | 400 | 100.0 | 96253 | Empty Sky -> artist: Sylvan Esso; Santana -> artist: Romane Santarelli; As Good As You've Been To This World -> artist: The Beatles |
| turso-trigram-cut50 | 400 | 400 | 100.0 | 11104 | Empty Sky -> artist: Sylvan Esso; Santana -> artist: Romane Santarelli; As Good As You've Been To This World -> artist: The Beatles |
| turso-trigram-cut70 | 400 | 400 | 100.0 | 4244 | Empty Sky -> artist: Sylvan Esso; Santana -> artist: Romane Santarelli; As Good As You've Been To This World -> artist: The Beatles |
| turso-trigram-rerank | 400 | 98 | 24.5 | 416 | Empty Sky -> track: Empty Threat - CHVRCHES; Santana -> artist: Romane Santarelli; Sade -> album: Sad Songs for Dirty Lovers ( Remaster)... |
| turso-trigram-bm25-one-index | 400 | 400 | 100.0 | 96253 | Empty Sky -> artist: Sylvan Esso; Santana -> artist: Santigold; As Good As You've Been To This World -> artist: The Beatles |
| turso-trigram-cut50-one-index | 400 | 400 | 100.0 | 12273 | Empty Sky -> artist: Sylvan Esso; Santana -> artist: Santigold; As Good As You've Been To This World -> artist: The Beatles |

## Best method

Best method: prefix-typo-anyletter-joined (95.3% overall), tied with prefix-typo-anyletter (95.0%, leader ahead on 19 of 20 seeds): the leader does not win every seed against them.
