# Search evaluation: library

## Parameters

- command: `tape-search-eval --seeds 1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20 --out results/library`
- library: `fixtures/library.tsv` (10000 tracks, 812 albums, 919 artists), hash `fnv1a64:b98756666e47ad14`
- absent names: `fixtures/absent.tsv` (112 usable, 20 sampled per seed)
- seeds: 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20; targets per seed: 50 tracks, 25 albums, 25 artists
- git commit: d661d7b
- queries per method: 31826
- timings recorded: yes

## Overall ranking

Mean over all queries of the gain, each query weighted by its type's weight. Per seed first, then mean, min and max over the seeds.

| # | method | score % | min % | max % | errors |
|---|---|---|---|---|---|
| 1 | prefix-typo-anyletter-joined | 86.2 | 84.3 | 88.5 | 0 |
| 2 | prefix-typo-anyletter | 85.9 | 83.8 | 88.3 | 0 |
| 3 | prefix-typo-joined | 84.9 | 83.0 | 87.1 | 0 |
| 4 | prefix-typo-always | 84.5 | 82.2 | 86.7 | 0 |
| 5 | prefix-typo | 84.4 | 82.2 | 86.7 | 0 |
| 6 | trigram | 84.3 | 82.4 | 85.8 | 0 |
| 7 | turso-trigram-rerank | 84.3 | 82.4 | 85.8 | 0 |
| 8 | trigram-70 | 82.7 | 80.8 | 84.3 | 0 |
| 9 | turso-trigram-bm25 | 81.8 | 79.3 | 84.8 | 0 |
| 10 | turso-trigram-cut50 | 81.7 | 79.2 | 84.6 | 0 |
| 11 | turso-trigram-cut70 | 80.9 | 78.5 | 83.4 | 0 |
| 12 | turso-trigram-bm25-one-index | 80.5 | 78.1 | 83.7 | 0 |
| 13 | turso-trigram-cut50-one-index | 80.4 | 78.0 | 83.6 | 0 |
| 14 | trigram-80 | 79.7 | 77.7 | 81.6 | 0 |
| 15 | prefix-nucleo | 74.2 | 72.2 | 76.0 | 0 |
| 16 | prefix-joined | 69.7 | 67.7 | 71.6 | 0 |
| 17 | prefix-ascii | 69.2 | 67.1 | 71.2 | 0 |
| 18 | prefix | 69.2 | 67.2 | 71.3 | 0 |
| 19 | turso-fts-prefix | 69.2 | 67.2 | 71.3 | 0 |
| 20 | turso-fts-ngram | 68.4 | 66.5 | 69.8 | 0 |
| 21 | nucleo | 66.8 | 64.8 | 69.0 | 0 |
| 22 | turso-fts-default | 60.2 | 58.5 | 62.3 | 0 |
| 23 | like | 48.3 | 46.0 | 50.7 | 0 |

Top two, paired per seed: **prefix-typo-anyletter-joined** minus **prefix-typo-anyletter** = +0.37 points on average (seed 1: +0.19, seed 2: +0.12, seed 3: +0.24, seed 4: +0.39, seed 5: +0.62, seed 6: +0.54, seed 7: +0.68, seed 8: +0.51, seed 9: +0.12, seed 10: +0.56, seed 11: +0.14, seed 12: +0.12, seed 13: +0.97, seed 14: +0.36, seed 15: +0.35, seed 16: +0.19, seed 17: +0.23, seed 18: +0.25, seed 19: +0.24, seed 20: +0.68). Seed-to-seed spread (max - min): 4.23 points for the first, 4.50 for the second. The leader wins on every seed, but the gap is within the seed-to-seed spread of the scores: it is a small but consistent difference, so treat it as a weak preference.

## Mean gain by query type (%)

Gain: 1st 1.0, 2nd 0.7, 3rd 0.5, 4th 0.35, 5th 0.25, else 0, on the adjusted rank in the target's own section. Best of each row in bold.

| query type | weight | n | like | prefix | prefix-ascii | prefix-joined | prefix-typo | prefix-typo-anyletter | prefix-typo-joined | prefix-typo-anyletter-joined | prefix-typo-always | nucleo | prefix-nucleo | trigram | trigram-70 | trigram-80 | turso-fts-default | turso-fts-ngram | turso-fts-prefix | turso-trigram-bm25 | turso-trigram-cut50 | turso-trigram-cut70 | turso-trigram-rerank | turso-trigram-bm25-one-index | turso-trigram-cut50-one-index |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| exact | 10 | 2000 | 94.7 | 99.7 | 99.7 | 99.7 | 99.7 | 99.7 | 99.7 | 99.7 | 99.7 | 95.2 | **99.8** | 99.5 | 99.5 | 99.5 | 99.7 | 99.2 | 99.7 | 98.6 | 98.6 | 98.6 | 99.5 | 97.6 | 97.6 |
| lowercase | 10 | 1939 | 94.8 | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | 95.2 | **100.0** | 99.9 | 99.9 | 99.9 | **100.0** | 99.7 | **100.0** | 98.9 | 98.9 | 98.9 | 99.9 | 97.9 | 97.9 |
| uppercase | 3 | 1897 | 95.0 | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | **100.0** | 0.1 | **100.0** | 99.9 | 99.9 | 99.9 | **100.0** | **100.0** | **100.0** | 99.0 | 99.0 | 99.0 | 99.9 | 98.1 | 98.1 |
| no_accents | 8 | 121 | 0.0 | 93.4 | **100.0** | **100.0** | 94.2 | 94.2 | **100.0** | **100.0** | 94.2 | 79.9 | 96.7 | 98.4 | 97.6 | 96.4 | 8.3 | 11.6 | 93.4 | 97.9 | 97.9 | 97.9 | 98.4 | 98.2 | 98.2 |
| no_punctuation | 8 | 645 | 4.0 | 86.4 | 86.4 | **99.5** | 87.7 | 89.3 | **99.5** | **99.5** | 87.7 | 97.1 | 98.1 | 99.4 | 99.2 | 97.6 | 84.7 | 84.0 | 86.4 | 98.3 | 98.3 | 98.3 | 99.4 | 98.2 | 98.2 |
| first_word | 5 | 1551 | 42.6 | 55.7 | 55.6 | 55.6 | 55.7 | 55.7 | 55.6 | 55.6 | 55.7 | 46.3 | 55.7 | 49.9 | 49.9 | 49.9 | **57.8** | 55.1 | 55.7 | 47.0 | 46.6 | 44.6 | 49.9 | 45.0 | 44.3 |
| first_8 | 6 | 1596 | 78.3 | 83.1 | 83.1 | 83.1 | 83.1 | 83.1 | 83.1 | 83.1 | 83.1 | 76.7 | 83.1 | 79.7 | 79.7 | 79.7 | 26.5 | **83.2** | 83.1 | 71.2 | 70.9 | 69.3 | 79.7 | 67.3 | 66.8 |
| first_5 | 4 | 1846 | 56.7 | **70.6** | **70.6** | **70.6** | **70.6** | **70.6** | **70.6** | **70.6** | **70.6** | 56.4 | **70.6** | 64.1 | 64.1 | 64.1 | 21.3 | 70.0 | **70.6** | 58.4 | 58.0 | 56.4 | 64.1 | 54.5 | 54.0 |
| first_3 | 2 | 1954 | 26.6 | 48.7 | 48.7 | 48.7 | 48.7 | 48.7 | 48.7 | 48.7 | 48.7 | 35.4 | **48.8** | 42.1 | 42.1 | 42.1 | 8.8 | 47.0 | 48.7 | 39.5 | 39.4 | 38.4 | 42.1 | 36.6 | 36.5 |
| later_word | 3 | 1431 | 59.4 | 58.0 | 58.0 | 58.0 | 58.0 | 58.0 | 58.0 | 58.0 | 57.9 | 61.8 | 58.0 | **64.3** | **64.3** | **64.3** | 60.2 | 57.3 | 58.0 | 60.0 | 59.8 | 57.9 | **64.3** | 57.7 | 57.6 |
| two_words_reversed | 2 | 1539 | 0.8 | 79.2 | 79.1 | 79.1 | 79.2 | 79.2 | 79.1 | 79.1 | 79.2 | 80.0 | 79.2 | **83.0** | **83.0** | **83.0** | 81.2 | 78.9 | 79.2 | 76.0 | 75.8 | 74.7 | **83.0** | 73.0 | 72.5 |
| track_and_artist | 8 | 993 | 0.0 | 88.6 | 88.2 | 88.2 | 88.6 | 88.6 | 88.2 | 88.2 | 88.6 | **92.3** | 88.6 | 91.7 | 91.7 | 91.7 | 90.4 | 84.8 | 88.6 | 80.5 | 80.5 | 78.7 | 91.7 | 82.8 | 82.8 |
| artist_and_track | 6 | 993 | 0.0 | 87.7 | 87.4 | 87.4 | 87.7 | 87.7 | 87.4 | 87.4 | 87.7 | **91.3** | 87.7 | 91.2 | 91.2 | 91.2 | 89.8 | 84.3 | 87.7 | 79.3 | 79.3 | 77.4 | 91.2 | 81.0 | 81.0 |
| album_and_artist | 6 | 497 | 1.3 | 96.8 | 96.7 | 96.7 | 96.8 | 96.8 | 96.7 | 96.7 | 96.8 | 94.3 | 96.8 | **97.3** | **97.3** | **97.3** | 97.2 | 94.9 | 96.8 | 92.3 | 91.8 | 89.0 | **97.3** | 91.9 | 91.3 |
| typo_swap | 3 | 1702 | 0.0 | 0.0 | 0.0 | 0.0 | 96.5 | 96.5 | 96.5 | 96.5 | **96.6** | 20.0 | 20.0 | 84.1 | 66.3 | 43.1 | 0.0 | 0.0 | 0.0 | 93.8 | 93.7 | 93.6 | 84.1 | 91.8 | 91.7 |
| typo_missing | 3 | 1702 | 8.2 | 18.2 | 18.2 | 18.2 | 95.0 | 94.6 | 94.9 | 94.5 | 95.2 | 95.7 | 95.6 | 96.6 | 92.8 | 80.2 | 0.0 | 18.5 | 18.2 | **97.5** | **97.5** | 97.4 | 96.6 | 95.8 | 95.8 |
| typo_extra | 3 | 1702 | 0.0 | 0.0 | 0.0 | 0.1 | 97.1 | 97.0 | 97.0 | 96.9 | 97.1 | 18.4 | 18.4 | **99.6** | 97.4 | 88.3 | 0.0 | 0.1 | 0.0 | 99.2 | 99.2 | 99.2 | **99.6** | 98.3 | 98.3 |
| typo_keyboard | 3 | 1667 | 0.0 | 0.0 | 0.0 | 0.0 | 96.7 | 96.7 | 96.7 | 96.7 | 96.7 | 8.3 | 8.3 | 92.8 | 84.1 | 62.0 | 0.0 | 0.0 | 0.0 | **97.5** | 97.5 | 97.4 | 92.8 | 95.9 | 95.9 |
| first_5_with_typo | 2 | 1819 | 3.4 | 5.5 | 5.5 | 5.5 | 39.1 | 38.2 | 39.0 | 38.1 | **39.7** | 23.7 | 22.8 | 30.5 | 19.0 | 15.1 | 0.2 | 5.4 | 5.5 | 32.9 | 32.5 | 31.0 | 30.5 | 30.9 | 30.6 |
| typo_first_letter | 1 | 1856 | 0.0 | 0.0 | 0.0 | 0.0 | 0.4 | 94.2 | 0.4 | 94.2 | 0.4 | 1.5 | 1.5 | 84.1 | 73.7 | 46.3 | 0.0 | 0.1 | 0.0 | **96.0** | 96.0 | 95.9 | 84.1 | 93.5 | 93.5 |
| two_typos | 1 | 653 | 0.0 | 0.0 | 0.0 | 0.0 | 86.7 | 86.7 | 86.7 | 86.7 | 86.7 | 10.4 | 10.4 | 74.1 | 57.6 | 33.2 | 0.0 | 0.0 | 0.0 | **95.2** | **95.2** | 95.2 | 74.1 | 94.4 | 94.4 |
| inside_word | 1 | 1323 | **52.7** | 0.1 | 0.1 | 0.1 | 0.1 | 15.5 | 0.1 | 15.4 | 0.1 | 15.1 | 13.8 | 20.4 | 7.2 | 3.8 | 0.0 | 51.5 | 0.1 | 43.1 | 42.6 | 40.5 | 20.4 | 41.0 | 40.3 |
| absent | 5 | 400 | **93.0** | 84.8 | 84.8 | 84.8 | 77.2 | 74.5 | 77.2 | 74.5 | 77.2 | 24.0 | 22.8 | 29.8 | 49.8 | 67.8 | 86.0 | 83.2 | 84.8 | 0.0 | 0.0 | 0.0 | 29.8 | 0.0 | 0.0 |
| all (weighted) |  | 31826 | 48.3 | 69.2 | 69.2 | 69.7 | 84.4 | 85.9 | 84.9 | 86.2 | 84.5 | 66.8 | 74.2 | 84.3 | 82.7 | 79.7 | 60.2 | 68.4 | 69.2 | 81.8 | 81.7 | 80.9 | 84.3 | 80.5 | 80.4 |

## Found first / in the top 5 (%)

Share of queries where the target is first / within the first 5 of its section (adjusted rank).

| query type | like | prefix | prefix-ascii | prefix-joined | prefix-typo | prefix-typo-anyletter | prefix-typo-joined | prefix-typo-anyletter-joined | prefix-typo-always | nucleo | prefix-nucleo | trigram | trigram-70 | trigram-80 | turso-fts-default | turso-fts-ngram | turso-fts-prefix | turso-trigram-bm25 | turso-trigram-cut50 | turso-trigram-cut70 | turso-trigram-rerank | turso-trigram-bm25-one-index | turso-trigram-cut50-one-index |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| exact | 92.6 / 96.4 | 99.7 / 99.7 | 99.7 / 99.7 | 99.7 / 99.7 | 99.7 / 99.7 | 99.7 / 99.7 | 99.7 / 99.7 | 99.7 / 99.7 | 99.7 / 99.7 | 91.8 / 97.8 | 99.8 / 99.8 | 99.2 / 99.7 | 99.2 / 99.7 | 99.2 / 99.7 | 99.7 / 99.7 | 99.2 / 99.2 | 99.7 / 99.7 | 97.0 / 99.5 | 97.0 / 99.5 | 97.0 / 99.5 | 99.2 / 99.7 | 95.4 / 99.0 | 95.4 / 99.0 |
| lowercase | 92.6 / 96.4 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 91.5 / 97.9 | 100.0 / 100.0 | 99.6 / 100.0 | 99.6 / 100.0 | 99.6 / 100.0 | 100.0 / 100.0 | 99.7 / 99.7 | 100.0 / 100.0 | 97.3 / 99.8 | 97.3 / 99.8 | 97.3 / 99.8 | 99.6 / 100.0 | 95.7 / 99.3 | 95.7 / 99.3 |
| uppercase | 93.0 / 96.6 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 0.1 / 0.1 | 100.0 / 100.0 | 99.6 / 100.0 | 99.6 / 100.0 | 99.6 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 100.0 / 100.0 | 97.4 / 99.8 | 97.4 / 99.8 | 97.4 / 99.8 | 99.6 / 100.0 | 95.9 / 99.4 | 95.9 / 99.4 |
| no_accents | 0.0 / 0.0 | 93.4 / 93.4 | 100.0 / 100.0 | 100.0 / 100.0 | 94.2 / 94.2 | 94.2 / 94.2 | 100.0 / 100.0 | 100.0 / 100.0 | 94.2 / 94.2 | 76.9 / 81.8 | 96.7 / 96.7 | 96.7 / 99.2 | 95.9 / 98.3 | 95.9 / 96.7 | 8.3 / 8.3 | 11.6 / 11.6 | 93.4 / 93.4 | 95.0 / 99.2 | 95.0 / 99.2 | 95.0 / 99.2 | 96.7 / 99.2 | 95.9 / 99.2 | 95.9 / 99.2 |
| no_punctuation | 4.0 / 4.0 | 86.2 / 86.5 | 86.2 / 86.5 | 98.6 / 100.0 | 87.4 / 87.9 | 89.0 / 89.5 | 98.6 / 100.0 | 98.6 / 100.0 | 87.4 / 87.9 | 93.5 / 98.9 | 97.4 / 98.6 | 98.4 / 99.8 | 98.3 / 99.7 | 96.7 / 98.0 | 84.5 / 84.8 | 83.6 / 84.2 | 86.2 / 86.5 | 96.3 / 99.7 | 96.3 / 99.7 | 96.3 / 99.7 | 98.4 / 99.8 | 95.8 / 99.7 | 95.8 / 99.7 |
| first_word | 29.7 / 53.4 | 41.3 / 67.8 | 41.3 / 67.6 | 41.3 / 67.6 | 41.3 / 67.8 | 41.3 / 67.8 | 41.3 / 67.6 | 41.3 / 67.6 | 41.3 / 67.8 | 31.8 / 58.7 | 41.3 / 67.8 | 36.6 / 61.0 | 36.6 / 61.0 | 36.6 / 61.0 | 43.4 / 69.9 | 41.3 / 66.7 | 41.3 / 67.8 | 33.1 / 59.4 | 33.1 / 58.6 | 33.1 / 54.4 | 36.6 / 61.0 | 31.2 / 57.1 | 31.2 / 56.0 |
| first_8 | 67.3 / 86.8 | 72.3 / 91.2 | 72.3 / 91.2 | 72.3 / 91.2 | 72.3 / 91.2 | 72.3 / 91.2 | 72.3 / 91.2 | 72.3 / 91.2 | 72.3 / 91.2 | 62.8 / 87.7 | 72.3 / 91.2 | 67.8 / 89.0 | 67.8 / 89.0 | 67.8 / 89.0 | 21.4 / 30.4 | 72.5 / 91.2 | 72.3 / 91.2 | 56.6 / 83.7 | 56.6 / 83.1 | 56.6 / 79.8 | 67.8 / 89.0 | 52.5 / 79.8 | 52.5 / 79.1 |
| first_5 | 42.8 / 68.3 | 55.1 / 82.9 | 55.1 / 82.9 | 55.1 / 82.9 | 55.1 / 82.9 | 55.1 / 82.9 | 55.1 / 82.9 | 55.1 / 82.9 | 55.1 / 82.9 | 41.7 / 69.1 | 55.1 / 82.9 | 49.9 / 76.1 | 49.9 / 76.1 | 49.9 / 76.1 | 15.7 / 26.0 | 54.7 / 82.1 | 55.1 / 82.9 | 43.9 / 70.9 | 43.9 / 70.1 | 43.9 / 66.7 | 49.9 / 76.1 | 41.2 / 66.6 | 41.2 / 65.5 |
| first_3 | 15.3 / 37.5 | 33.2 / 62.9 | 33.2 / 62.8 | 33.2 / 62.8 | 33.2 / 62.9 | 33.2 / 62.9 | 33.2 / 62.8 | 33.2 / 62.8 | 33.2 / 62.9 | 22.4 / 47.7 | 33.3 / 63.0 | 29.2 / 53.9 | 29.2 / 53.9 | 29.2 / 53.9 | 5.8 / 11.4 | 32.1 / 60.7 | 33.2 / 62.9 | 27.1 / 52.1 | 27.1 / 51.7 | 27.1 / 49.2 | 29.2 / 53.9 | 25.5 / 47.2 | 25.5 / 46.9 |
| later_word | 45.6 / 70.7 | 42.5 / 70.6 | 42.5 / 70.6 | 42.4 / 70.6 | 42.5 / 70.6 | 42.5 / 70.6 | 42.4 / 70.6 | 42.4 / 70.6 | 42.5 / 70.6 | 47.0 / 74.1 | 42.5 / 70.6 | 50.2 / 75.7 | 50.2 / 75.7 | 50.2 / 75.7 | 45.2 / 71.8 | 41.8 / 70.2 | 42.5 / 70.6 | 45.8 / 71.6 | 45.8 / 71.3 | 45.8 / 67.3 | 50.2 / 75.7 | 43.3 / 69.3 | 43.3 / 69.0 |
| two_words_reversed | 0.7 / 0.8 | 66.7 / 88.8 | 66.7 / 88.6 | 66.7 / 88.6 | 66.7 / 88.8 | 66.7 / 88.8 | 66.7 / 88.6 | 66.7 / 88.6 | 66.7 / 88.8 | 67.8 / 89.2 | 66.7 / 88.8 | 74.0 / 90.3 | 74.0 / 90.3 | 74.0 / 90.3 | 69.3 / 90.4 | 66.5 / 88.5 | 66.7 / 88.8 | 63.4 / 86.3 | 63.4 / 85.8 | 63.4 / 83.9 | 74.0 / 90.3 | 60.6 / 83.3 | 60.6 / 82.5 |
| track_and_artist | 0.0 / 0.0 | 81.8 / 93.5 | 81.4 / 93.2 | 81.4 / 93.2 | 81.8 / 93.5 | 81.8 / 93.5 | 81.4 / 93.2 | 81.4 / 93.2 | 81.8 / 93.5 | 85.8 / 96.8 | 81.8 / 93.5 | 85.9 / 96.3 | 85.9 / 96.3 | 85.9 / 96.3 | 83.9 / 95.4 | 77.8 / 90.1 | 81.8 / 93.5 | 69.6 / 90.1 | 69.6 / 90.0 | 69.6 / 86.2 | 85.9 / 96.3 | 72.6 / 90.8 | 72.6 / 90.8 |
| artist_and_track | 0.0 / 0.0 | 81.0 / 92.4 | 80.7 / 92.1 | 80.7 / 92.1 | 81.0 / 92.4 | 81.0 / 92.4 | 80.7 / 92.1 | 80.7 / 92.1 | 81.0 / 92.4 | 84.5 / 95.9 | 81.0 / 92.4 | 85.4 / 95.8 | 85.4 / 95.8 | 85.4 / 95.8 | 83.2 / 94.8 | 77.3 / 89.7 | 81.0 / 92.4 | 67.9 / 89.1 | 67.9 / 89.1 | 67.9 / 84.8 | 85.4 / 95.8 | 70.8 / 89.2 | 70.8 / 89.2 |
| album_and_artist | 1.2 / 1.4 | 90.3 / 100.0 | 90.1 / 100.0 | 90.1 / 100.0 | 90.3 / 100.0 | 90.3 / 100.0 | 90.1 / 100.0 | 90.1 / 100.0 | 90.3 / 100.0 | 86.1 / 99.6 | 90.3 / 100.0 | 93.0 / 99.8 | 93.0 / 99.8 | 93.0 / 99.8 | 91.5 / 100.0 | 88.3 / 98.2 | 90.3 / 100.0 | 81.1 / 99.4 | 81.1 / 98.6 | 81.1 / 93.6 | 93.0 / 99.8 | 79.9 / 99.4 | 79.9 / 98.4 |
| typo_swap | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 93.5 / 98.5 | 93.5 / 98.5 | 93.5 / 98.5 | 93.5 / 98.5 | 93.5 / 98.6 | 19.3 / 20.4 | 19.3 / 20.4 | 83.2 / 84.9 | 65.8 / 66.6 | 42.9 / 43.2 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 90.4 / 96.1 | 90.4 / 96.0 | 90.4 / 95.7 | 83.2 / 84.9 | 87.4 / 95.1 | 87.4 / 94.8 |
| typo_missing | 8.0 / 8.3 | 17.7 / 18.4 | 17.7 / 18.4 | 17.7 / 18.4 | 91.8 / 97.2 | 91.4 / 96.8 | 91.7 / 97.1 | 91.2 / 96.8 | 91.8 / 97.6 | 92.4 / 97.9 | 92.7 / 97.5 | 95.5 / 97.4 | 92.1 / 93.3 | 79.7 / 80.4 | 0.0 / 0.0 | 18.0 / 18.9 | 17.7 / 18.4 | 95.4 / 98.8 | 95.4 / 98.8 | 95.4 / 98.6 | 95.5 / 97.4 | 92.7 / 97.9 | 92.7 / 97.9 |
| typo_extra | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.1 / 0.1 | 94.5 / 98.8 | 94.4 / 98.8 | 94.4 / 98.7 | 94.3 / 98.7 | 94.5 / 98.9 | 18.1 / 18.6 | 18.1 / 18.6 | 99.1 / 99.9 | 96.8 / 97.6 | 87.9 / 88.5 | 0.0 / 0.0 | 0.1 / 0.1 | 0.0 / 0.0 | 97.9 / 99.9 | 97.9 / 99.9 | 97.9 / 99.9 | 99.1 / 99.9 | 95.8 / 99.6 | 95.8 / 99.6 |
| typo_keyboard | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 93.6 / 98.8 | 93.5 / 98.8 | 93.6 / 98.8 | 93.5 / 98.8 | 93.6 / 98.8 | 8.1 / 8.3 | 8.1 / 8.3 | 92.0 / 93.2 | 83.7 / 84.3 | 61.8 / 62.1 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 94.8 / 99.2 | 94.8 / 99.2 | 94.8 / 99.0 | 92.0 / 93.2 | 92.3 / 98.3 | 92.3 / 98.3 |
| first_5_with_typo | 1.9 / 4.7 | 3.5 / 7.3 | 3.5 / 7.3 | 3.5 / 7.3 | 26.9 / 50.5 | 26.1 / 49.4 | 26.8 / 50.4 | 25.9 / 49.3 | 27.2 / 51.5 | 16.4 / 30.5 | 15.9 / 29.1 | 22.0 / 38.2 | 14.2 / 23.6 | 11.7 / 18.4 | 0.2 / 0.2 | 3.5 / 7.0 | 3.5 / 7.3 | 22.5 / 43.2 | 22.5 / 42.2 | 22.5 / 38.9 | 22.0 / 38.2 | 21.7 / 40.1 | 21.7 / 39.5 |
| typo_first_letter | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.3 / 0.4 | 90.4 / 96.9 | 0.3 / 0.4 | 90.4 / 96.9 | 0.3 / 0.4 | 1.5 / 1.6 | 1.5 / 1.5 | 81.8 / 85.7 | 72.3 / 74.6 | 46.0 / 46.6 | 0.0 / 0.0 | 0.1 / 0.1 | 0.0 / 0.0 | 93.0 / 97.8 | 93.0 / 97.7 | 93.0 / 97.6 | 81.8 / 85.7 | 89.3 / 96.2 | 89.3 / 96.2 |
| two_typos | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 85.3 / 87.6 | 85.3 / 87.6 | 85.3 / 87.6 | 85.3 / 87.6 | 85.3 / 87.6 | 10.3 / 10.4 | 10.3 / 10.4 | 73.7 / 74.3 | 57.4 / 57.7 | 33.2 / 33.2 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 93.1 / 96.5 | 93.1 / 96.5 | 93.1 / 96.3 | 73.7 / 74.3 | 91.4 / 96.2 | 91.4 / 96.2 |
| inside_word | 38.9 / 65.2 | 0.0 / 0.1 | 0.0 / 0.1 | 0.0 / 0.1 | 0.1 / 0.2 | 10.2 / 21.0 | 0.1 / 0.2 | 10.0 / 20.9 | 0.1 / 0.2 | 7.3 / 23.4 | 7.0 / 21.1 | 14.1 / 25.8 | 5.1 / 8.8 | 2.8 / 4.5 | 0.0 / 0.0 | 37.7 / 64.2 | 0.0 / 0.1 | 30.2 / 55.3 | 30.2 / 54.0 | 30.2 / 48.9 | 14.1 / 25.8 | 28.8 / 52.5 | 28.8 / 50.7 |
| absent | 93.0 / 93.0 | 84.8 / 84.8 | 84.8 / 84.8 | 84.8 / 84.8 | 77.2 / 77.2 | 74.5 / 74.5 | 77.2 / 77.2 | 74.5 / 74.5 | 77.2 / 77.2 | 24.0 / 24.0 | 22.8 / 22.8 | 29.8 / 29.8 | 49.8 / 49.8 | 67.8 / 67.8 | 86.0 / 86.0 | 83.2 / 83.2 | 84.8 / 84.8 | 0.0 / 0.0 | 0.0 / 0.0 | 0.0 / 0.0 | 29.8 / 29.8 | 0.0 / 0.0 | 0.0 / 0.0 |

## Weighted failures (% of the total weight lost)

Per query type, the weight a method lost (weight times one minus gain) as a share of all the weight of the run. A column adds up to 100 minus its overall score; the biggest numbers show where a method loses most.

| query type | like | prefix | prefix-ascii | prefix-joined | prefix-typo | prefix-typo-anyletter | prefix-typo-joined | prefix-typo-anyletter-joined | prefix-typo-always | nucleo | prefix-nucleo | trigram | trigram-70 | trigram-80 | turso-fts-default | turso-fts-ngram | turso-fts-prefix | turso-trigram-bm25 | turso-trigram-cut50 | turso-trigram-cut70 | turso-trigram-rerank | turso-trigram-bm25-one-index | turso-trigram-cut50-one-index |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| exact | 0.79 | 0.05 | 0.05 | 0.05 | 0.05 | 0.05 | 0.05 | 0.05 | 0.05 | 0.71 | 0.04 | 0.07 | 0.07 | 0.07 | 0.05 | 0.12 | 0.05 | 0.21 | 0.21 | 0.21 | 0.07 | 0.35 | 0.35 |
| lowercase | 0.76 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.69 | 0.00 | 0.02 | 0.02 | 0.02 | 0.00 | 0.04 | 0.00 | 0.16 | 0.16 | 0.16 | 0.02 | 0.30 | 0.30 |
| uppercase | 0.21 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 0.00 | 4.25 | 0.00 | 0.01 | 0.01 | 0.01 | 0.00 | 0.00 | 0.00 | 0.04 | 0.04 | 0.04 | 0.01 | 0.08 | 0.08 |
| no_accents | 0.72 | 0.05 | 0.00 | 0.00 | 0.04 | 0.04 | 0.00 | 0.00 | 0.04 | 0.15 | 0.02 | 0.01 | 0.02 | 0.03 | 0.66 | 0.64 | 0.05 | 0.01 | 0.01 | 0.01 | 0.01 | 0.01 | 0.01 |
| no_punctuation | 3.70 | 0.52 | 0.52 | 0.02 | 0.47 | 0.41 | 0.02 | 0.02 | 0.47 | 0.11 | 0.07 | 0.02 | 0.03 | 0.09 | 0.59 | 0.62 | 0.52 | 0.06 | 0.06 | 0.06 | 0.02 | 0.07 | 0.07 |
| first_word | 3.33 | 2.57 | 2.57 | 2.57 | 2.57 | 2.57 | 2.57 | 2.57 | 2.57 | 3.11 | 2.57 | 2.90 | 2.90 | 2.90 | 2.44 | 2.60 | 2.57 | 3.07 | 3.09 | 3.21 | 2.90 | 3.19 | 3.22 |
| first_8 | 1.55 | 1.21 | 1.21 | 1.21 | 1.21 | 1.21 | 1.21 | 1.21 | 1.21 | 1.67 | 1.21 | 1.45 | 1.45 | 1.45 | 5.26 | 1.21 | 1.21 | 2.06 | 2.08 | 2.20 | 1.45 | 2.34 | 2.37 |
| first_5 | 2.39 | 1.62 | 1.62 | 1.62 | 1.62 | 1.62 | 1.62 | 1.62 | 1.62 | 2.40 | 1.62 | 1.98 | 1.98 | 1.98 | 4.34 | 1.66 | 1.62 | 2.30 | 2.32 | 2.41 | 1.98 | 2.51 | 2.54 |
| first_3 | 2.14 | 1.50 | 1.50 | 1.50 | 1.50 | 1.50 | 1.50 | 1.50 | 1.50 | 1.89 | 1.49 | 1.69 | 1.69 | 1.69 | 2.66 | 1.55 | 1.50 | 1.76 | 1.77 | 1.80 | 1.69 | 1.85 | 1.85 |
| later_word | 1.30 | 1.35 | 1.35 | 1.35 | 1.35 | 1.35 | 1.35 | 1.35 | 1.35 | 1.22 | 1.35 | 1.15 | 1.15 | 1.15 | 1.28 | 1.37 | 1.35 | 1.28 | 1.29 | 1.35 | 1.15 | 1.36 | 1.36 |
| two_words_reversed | 2.28 | 0.48 | 0.48 | 0.48 | 0.48 | 0.48 | 0.48 | 0.48 | 0.48 | 0.46 | 0.48 | 0.39 | 0.39 | 0.39 | 0.43 | 0.48 | 0.48 | 0.55 | 0.56 | 0.58 | 0.39 | 0.62 | 0.63 |
| track_and_artist | 5.93 | 0.68 | 0.70 | 0.70 | 0.68 | 0.68 | 0.70 | 0.70 | 0.68 | 0.46 | 0.68 | 0.49 | 0.49 | 0.49 | 0.57 | 0.90 | 0.68 | 1.16 | 1.16 | 1.27 | 0.49 | 1.02 | 1.02 |
| artist_and_track | 4.45 | 0.55 | 0.56 | 0.56 | 0.55 | 0.55 | 0.56 | 0.56 | 0.55 | 0.39 | 0.55 | 0.39 | 0.39 | 0.39 | 0.45 | 0.70 | 0.55 | 0.92 | 0.92 | 1.01 | 0.39 | 0.84 | 0.84 |
| album_and_artist | 2.20 | 0.07 | 0.07 | 0.07 | 0.07 | 0.07 | 0.07 | 0.07 | 0.07 | 0.13 | 0.07 | 0.06 | 0.06 | 0.06 | 0.06 | 0.11 | 0.07 | 0.17 | 0.18 | 0.25 | 0.06 | 0.18 | 0.19 |
| typo_swap | 3.81 | 3.81 | 3.81 | 3.81 | 0.13 | 0.14 | 0.13 | 0.13 | 0.13 | 3.05 | 3.05 | 0.61 | 1.29 | 2.17 | 3.81 | 3.81 | 3.81 | 0.24 | 0.24 | 0.24 | 0.61 | 0.31 | 0.32 |
| typo_missing | 3.50 | 3.12 | 3.12 | 3.12 | 0.19 | 0.21 | 0.19 | 0.21 | 0.18 | 0.16 | 0.17 | 0.13 | 0.27 | 0.76 | 3.81 | 3.11 | 3.12 | 0.10 | 0.10 | 0.10 | 0.13 | 0.16 | 0.16 |
| typo_extra | 3.81 | 3.81 | 3.81 | 3.81 | 0.11 | 0.11 | 0.12 | 0.12 | 0.11 | 3.11 | 3.11 | 0.01 | 0.10 | 0.45 | 3.81 | 3.81 | 3.81 | 0.03 | 0.03 | 0.03 | 0.01 | 0.06 | 0.06 |
| typo_keyboard | 3.74 | 3.74 | 3.74 | 3.74 | 0.12 | 0.12 | 0.12 | 0.12 | 0.12 | 3.43 | 3.43 | 0.27 | 0.59 | 1.42 | 3.74 | 3.74 | 3.74 | 0.09 | 0.09 | 0.10 | 0.27 | 0.15 | 0.15 |
| first_5_with_typo | 2.63 | 2.57 | 2.57 | 2.57 | 1.66 | 1.68 | 1.66 | 1.68 | 1.64 | 2.07 | 2.10 | 1.89 | 2.20 | 2.31 | 2.71 | 2.57 | 2.57 | 1.82 | 1.83 | 1.87 | 1.89 | 1.88 | 1.88 |
| typo_first_letter | 1.39 | 1.39 | 1.39 | 1.39 | 1.38 | 0.08 | 1.38 | 0.08 | 1.38 | 1.37 | 1.37 | 0.22 | 0.36 | 0.74 | 1.39 | 1.38 | 1.39 | 0.06 | 0.06 | 0.06 | 0.22 | 0.09 | 0.09 |
| two_typos | 0.49 | 0.49 | 0.49 | 0.49 | 0.06 | 0.06 | 0.06 | 0.06 | 0.06 | 0.44 | 0.44 | 0.13 | 0.21 | 0.33 | 0.49 | 0.49 | 0.49 | 0.02 | 0.02 | 0.02 | 0.13 | 0.03 | 0.03 |
| inside_word | 0.47 | 0.99 | 0.99 | 0.99 | 0.99 | 0.83 | 0.99 | 0.84 | 0.99 | 0.84 | 0.85 | 0.79 | 0.92 | 0.95 | 0.99 | 0.48 | 0.99 | 0.56 | 0.57 | 0.59 | 0.79 | 0.58 | 0.59 |
| absent | 0.10 | 0.23 | 0.23 | 0.23 | 0.34 | 0.38 | 0.34 | 0.38 | 0.34 | 1.14 | 1.15 | 1.05 | 0.75 | 0.48 | 0.21 | 0.25 | 0.23 | 1.49 | 1.49 | 1.49 | 1.05 | 1.49 | 1.49 |
| **total lost** | 51.70 | 30.78 | 30.78 | 30.28 | 15.57 | 14.14 | 15.13 | 13.77 | 15.54 | 33.24 | 25.81 | 15.73 | 17.35 | 20.33 | 39.77 | 31.63 | 30.78 | 18.18 | 18.29 | 19.06 | 15.73 | 19.50 | 19.64 |

## Speed and footprint

| method | prepare ms | mean us/query | p95 us | max us | footprint |
|---|---|---|---|---|---|
| like | 12.0 | 394 | 600 | 2094 | 1285 KB (memory) |
| prefix | 29.3 | 271 | 417 | 1921 | 2910 KB (memory) |
| prefix-ascii | 35.4 | 272 | 416 | 2009 | 2909 KB (memory) |
| prefix-joined | 34.5 | 287 | 437 | 1803 | 2948 KB (memory) |
| prefix-typo | 29.3 | 440 | 998 | 5065 | 2910 KB (memory) |
| prefix-typo-anyletter | 28.7 | 1075 | 4026 | 24706 | 2910 KB (memory) |
| prefix-typo-joined | 34.6 | 459 | 1036 | 5356 | 2948 KB (memory) |
| prefix-typo-anyletter-joined | 34.5 | 1124 | 4241 | 25505 | 2948 KB (memory) |
| prefix-typo-always | 28.4 | 398 | 711 | 3364 | 2910 KB (memory) |
| nucleo | 10.7 | 1685 | 2416 | 4610 | 633 KB (memory) |
| prefix-nucleo | 38.0 | 902 | 2284 | 3982 | 3543 KB (memory) |
| trigram | 31.2 | 1293 | 2514 | 5489 | 5298 KB (memory) |
| trigram-70 | 31.0 | 1284 | 2515 | 5334 | 5298 KB (memory) |
| trigram-80 | 31.7 | 1283 | 2513 | 5490 | 5298 KB (memory) |
| turso-fts-default | 152.2 | 238 | 492 | 2570 | 1594 KB (disk) |
| turso-fts-ngram | 212.7 | 565 | 1242 | 5316 | 4314 KB (disk) |
| turso-fts-prefix | 204.7 | 295 | 572 | 2865 | 5040 KB (disk) |
| turso-trigram-bm25 | 170.0 | 1462 | 2457 | 6127 | 3222 KB (disk) |
| turso-trigram-cut50 | 167.8 | 1434 | 2430 | 6394 | 3214 KB (disk) |
| turso-trigram-cut70 | 171.1 | 1405 | 2400 | 6458 | 3226 KB (disk) |
| turso-trigram-rerank | 167.6 | 15863 | 27163 | 46165 | 3226 KB (disk) |
| turso-trigram-bm25-one-index | 164.3 | 4122 | 6798 | 15010 | 3663 KB (disk) |
| turso-trigram-cut50-one-index | 169.7 | 3993 | 6643 | 14946 | 3650 KB (disk) |

## Worst failures by method

The 10 queries that lost the most weight, with what the method showed first in the target's section.

### like

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | exact | 10.0 | Just | track Just | rank 89 | Just as the Tide Was a Flowing - 10,000 Maniacs |
| 1 | lowercase | 10.0 | just | track Just | rank 89 | Just as the Tide Was a Flowing - 10,000 Maniacs |
| 1 | exact | 10.0 | Everybody | track Everybody | rank 15 | Don’t Be Light (edit) - Air |
| 1 | lowercase | 10.0 | everybody | track Everybody | rank 15 | Don’t Be Light (edit) - Air |
| 1 | exact | 10.0 | Mogwai Fear Satan | track Mogwai Fear Satan | rank 6 | Mogwai Fear Satan (Mogwai remix) - Mogwai |
| 1 | lowercase | 10.0 | mogwai fear satan | track Mogwai Fear Satan | rank 6 | Mogwai Fear Satan (Mogwai remix) - Mogwai |
| 1 | exact | 10.0 | Ólafur Arnalds | artist Ólafur Arnalds | not found | (nothing) |
| 1 | lowercase | 10.0 | ólafur arnalds | artist Ólafur Arnalds | not found | (nothing) |
| 2 | exact | 10.0 | Intro | track Intro | rank 16 | Intro - 2Pac |
| 2 | lowercase | 10.0 | intro | track Intro | rank 16 | Intro - 2Pac |

### prefix

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |

### prefix-ascii

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |

### prefix-joined

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |

### prefix-typo

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |

### prefix-typo-anyletter

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |

### prefix-typo-joined

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |

### prefix-typo-anyletter-joined

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |

### prefix-typo-always

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |

### nucleo

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | exact | 10.0 | Crazy You | track Crazy You | rank 10 | Crazy for You - Adele |
| 1 | lowercase | 10.0 | crazy you | track Crazy You | rank 10 | Crazy for You - Adele |
| 1 | exact | 10.0 | Just | track Just | rank 88 | Just as the Tide Was a Flowing - 10,000 Maniacs |
| 1 | lowercase | 10.0 | just | track Just | rank 88 | Just as the Tide Was a Flowing - 10,000 Maniacs |
| 1 | exact | 10.0 | Mogwai Fear Satan | track Mogwai Fear Satan | rank 6 | Mogwai Fear Satan (Mogwai remix) - Mogwai |
| 1 | lowercase | 10.0 | mogwai fear satan | track Mogwai Fear Satan | rank 6 | Mogwai Fear Satan (Mogwai remix) - Mogwai |
| 2 | exact | 10.0 | Intro | track Intro | rank 11 | Intro - 2Pac |
| 2 | lowercase | 10.0 | intro | track Intro | rank 12 | Intro - 2Pac |
| 3 | exact | 10.0 | I Am | track I Am | rank 43 | You Know I’m No Good - Amy Winehouse |
| 3 | lowercase | 10.0 | i am | track I Am | rank 43 | You Know I’m No Good - Amy Winehouse |

### prefix-nucleo

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | 10,000 Maniacs |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | The Step - !!! |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | The Step - !!! |
| 18 | exact | 10.0 | !!! | artist !!! | not found | 10,000 Maniacs |
| 20 | exact | 10.0 | !!! | album !!! | not found | + - Ed Sheeran |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |
| 1 | track_and_artist | 8.0 | Mogwai Fear Mogwai | track Mogwai Fear Satan | rank 6 | Mogwai Fear Satan (Mogwai remix) - Mogwai |
| 2 | track_and_artist | 8.0 | The Interpol | track The New | rank 15 | Pioneer to the Falls - Interpol |

### trigram

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 17 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | You Rolling | track You Can Make It If You Try | rank 8 | Tell Me (You’re Coming Back) - The Rolling St... |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 6 | La marea - Manu Chao |

### trigram-70

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 17 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | You Rolling | track You Can Make It If You Try | rank 8 | Tell Me (You’re Coming Back) - The Rolling St... |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 6 | La marea - Manu Chao |

### trigram-80

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 17 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | You Rolling | track You Can Make It If You Try | rank 8 | Tell Me (You’re Coming Back) - The Rolling St... |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 6 | La marea - Manu Chao |

### turso-fts-default

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | no_punctuation | 8.0 | Its Working | track It's Working | not found | (nothing) |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 7 | La vie à 2 - Manu Chao |
| 1 | no_accents | 8.0 | Oratorio de Noel: II. - Deuxieme jour de Noel... | track Oratorio de Noël: II. - Deuxième jour de Noël... | not found | (nothing) |

### turso-fts-ngram

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | exact | 10.0 | P.L.U.C.K. | track P.L.U.C.K. | not found | (nothing) |
| 1 | lowercase | 10.0 | p.l.u.c.k. | track P.L.U.C.K. | not found | (nothing) |
| 3 | exact | 10.0 | F♯ A♯ ∞ | album F♯ A♯ ∞ | not found | (nothing) |
| 3 | lowercase | 10.0 | f♯ a♯ ∞ | album F♯ A♯ ∞ | not found | (nothing) |
| 4 | exact | 10.0 | 綾 | track 綾 | not found | (nothing) |
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 7 | exact | 10.0 | R.E.M. | artist R.E.M. | not found | (nothing) |
| 7 | lowercase | 10.0 | r.e.m. | artist R.E.M. | not found | (nothing) |
| 11 | exact | 10.0 | 9 | track 9 | not found | (nothing) |
| 11 | exact | 10.0 | F♯ A♯ ∞ | album F♯ A♯ ∞ | not found | (nothing) |

### turso-fts-prefix

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 6 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 9 | Lágrimas de oro - Manu Chao |
| 1 | track_and_artist | 8.0 | Oratorio de Orchestre | track Oratorio de Noël: II. - Deuxième jour de Noël... | rank 31 | Oratorio de Noël: I. - Premier jour de Noël, ... |

### turso-trigram-bm25

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 4 | exact | 10.0 | Every Everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 4 | lowercase | 10.0 | every everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 10 | exact | 10.0 | You | track You | rank 23 | For You - Prince |
| 10 | lowercase | 10.0 | you | track You | rank 23 | For You - Prince |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 14 | exact | 10.0 | The World of “O” | track The World of “O” | rank 7 | Fuck the World - 2Pac |
| 14 | lowercase | 10.0 | the world of “o” | track The World of “O” | rank 7 | Fuck the World - 2Pac |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |

### turso-trigram-cut50

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 4 | exact | 10.0 | Every Everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 4 | lowercase | 10.0 | every everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 10 | exact | 10.0 | You | track You | rank 23 | For You - Prince |
| 10 | lowercase | 10.0 | you | track You | rank 23 | For You - Prince |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 14 | exact | 10.0 | The World of “O” | track The World of “O” | rank 7 | Fuck the World - 2Pac |
| 14 | lowercase | 10.0 | the world of “o” | track The World of “O” | rank 7 | Fuck the World - 2Pac |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |

### turso-trigram-cut70

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 4 | exact | 10.0 | Every Everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 4 | lowercase | 10.0 | every everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 10 | exact | 10.0 | You | track You | rank 23 | For You - Prince |
| 10 | lowercase | 10.0 | you | track You | rank 23 | For You - Prince |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 14 | exact | 10.0 | The World of “O” | track The World of “O” | rank 7 | Fuck the World - 2Pac |
| 14 | lowercase | 10.0 | the world of “o” | track The World of “O” | rank 7 | Fuck the World - 2Pac |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |

### turso-trigram-rerank

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 6 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 13 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 15 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 17 | exact | 10.0 | !!!!!!! | track !!!!!!! | not found | (nothing) |
| 18 | exact | 10.0 | !!! | artist !!! | not found | (nothing) |
| 20 | exact | 10.0 | ✝ | album ✝ | not found | (nothing) |
| 20 | exact | 10.0 | !!! | album !!! | not found | (nothing) |
| 1 | track_and_artist | 8.0 | In Queen | track In the Lap of the Gods… Revisited | rank 17 | Hairspray Queen - Nirvana |
| 1 | track_and_artist | 8.0 | You Rolling | track You Can Make It If You Try | rank 8 | Tell Me (You’re Coming Back) - The Rolling St... |
| 1 | track_and_artist | 8.0 | La Manu | track La chinita | rank 6 | La marea - Manu Chao |

### turso-trigram-bm25-one-index

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | exact | 10.0 | Just | track Just | rank 14 | Genesis - Justice |
| 1 | lowercase | 10.0 | just | track Just | rank 14 | Genesis - Justice |
| 1 | exact | 10.0 | D Song | track D Song | rank 6 | Feel Good Song - Solange |
| 1 | lowercase | 10.0 | d song | track D Song | rank 6 | Feel Good Song - Solange |
| 4 | exact | 10.0 | Every Everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 4 | lowercase | 10.0 | every everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 4 | exact | 10.0 | SOLO | track SOLO | rank 6 | Solo Star - Solange |
| 4 | lowercase | 10.0 | solo | track SOLO | rank 6 | Solo Star - Solange |
| 5 | exact | 10.0 | Too Young | track Too Young | rank 9 | What Did You Do to My Life? - Neil Young |
| 5 | lowercase | 10.0 | too young | track Too Young | rank 9 | What Did You Do to My Life? - Neil Young |

### turso-trigram-cut50-one-index

| seed | type | lost | query | target | result | showed first |
|---|---|---|---|---|---|---|
| 1 | exact | 10.0 | Just | track Just | rank 14 | Genesis - Justice |
| 1 | lowercase | 10.0 | just | track Just | rank 14 | Genesis - Justice |
| 1 | exact | 10.0 | D Song | track D Song | rank 6 | Feel Good Song - Solange |
| 1 | lowercase | 10.0 | d song | track D Song | rank 6 | Feel Good Song - Solange |
| 4 | exact | 10.0 | Every Everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 4 | lowercase | 10.0 | every everything | track Every Everything | rank 6 | Everything Falls Apart - Hüsker Dü |
| 4 | exact | 10.0 | SOLO | track SOLO | rank 6 | Solo Star - Solange |
| 4 | lowercase | 10.0 | solo | track SOLO | rank 6 | Solo Star - Solange |
| 5 | exact | 10.0 | Too Young | track Too Young | rank 9 | What Did You Do to My Life? - Neil Young |
| 5 | lowercase | 10.0 | too young | track Too Young | rank 9 | What Did You Do to My Life? - Neil Young |

## Absent names

Names not in the library; success is showing nothing. Gain 1 when nothing is shown, else 0.

| method | queries | wrongly shown | % wrong | items shown | examples |
|---|---|---|---|---|---|
| like | 400 | 28 | 7.0 | 100 | One Time -> track: One Time 4 Your Mind - Nas; Justin Bieber -> artist: Carly Rae Jepsen with Justin Bieber; One Time -> track: One Time 4 Your Mind - Nas |
| prefix | 400 | 61 | 15.2 | 214 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| prefix-ascii | 400 | 61 | 15.2 | 214 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| prefix-joined | 400 | 61 | 15.2 | 214 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| prefix-typo | 400 | 91 | 22.8 | 915 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| prefix-typo-anyletter | 400 | 102 | 25.5 | 1292 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| prefix-typo-joined | 400 | 91 | 22.8 | 921 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| prefix-typo-anyletter-joined | 400 | 102 | 25.5 | 1298 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| prefix-typo-always | 400 | 91 | 22.8 | 1503 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| nucleo | 400 | 304 | 76.0 | 7138 | Janis Joplin -> artist: Joseph Haydn, Paul Hindemith, Jaan Rä...; Sad for Me -> artist: Frédéric Chopin, Dimitri Mitropoulos,...; Matthew & Son -> track: Piano Concerto No. 1 in E Minor, Op. 1... |
| prefix-nucleo | 400 | 309 | 77.2 | 4944 | Janis Joplin -> artist: Joseph Haydn, Paul Hindemith, Jaan Rä...; Sad for Me -> track: Murder Me Rachael - The National; Matthew & Son -> track: Piano Concerto No. 1 in E Minor, Op. 1... |
| trigram | 400 | 281 | 70.2 | 9974 | Sad for Me -> album: Sad Songs for Dirty Lovers - The National; Matthew & Son -> album: St. Matthew Passion - Bach; Akademie K...; One Time -> album: Love in the Time of Science - Emilíana... |
| trigram-70 | 400 | 201 | 50.2 | 3264 | Sad for Me -> album: Sad Songs for Dirty Lovers - The National; Matthew & Son -> album: St. Matthew Passion - Bach; Akademie K...; One Time -> album: Love in the Time of Science - Emilíana... |
| trigram-80 | 400 | 129 | 32.2 | 1255 | Sad for Me -> track: Murder Me Rachael - The National; Matthew & Son -> album: St. Matthew Passion - Bach; Akademie K...; One Time -> track: One More Time - Daft Punk |
| turso-fts-default | 400 | 56 | 14.0 | 122 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| turso-fts-ngram | 400 | 67 | 16.8 | 542 | Sad for Me -> track: Edit the Sad Parts - Modest Mouse; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| turso-fts-prefix | 400 | 61 | 15.2 | 214 | Sad for Me -> track: Murder Me Rachael - The National; One Time -> track: One Time 4 Your Mind - Nas; Cat Stevens -> track: Year of the Asthmatic Cat - Sufjan Ste... |
| turso-trigram-bm25 | 400 | 400 | 100.0 | 234334 | Janis Joplin -> artist: Janet Jackson; Sad for Me -> artist: Death Cab for Cutie; Matthew & Son -> artist: Massive Attack |
| turso-trigram-cut50 | 400 | 400 | 100.0 | 37822 | Janis Joplin -> artist: Janet Jackson; Sad for Me -> artist: Death Cab for Cutie; Matthew & Son -> artist: Massive Attack |
| turso-trigram-cut70 | 400 | 400 | 100.0 | 9265 | Janis Joplin -> artist: Janet Jackson; Sad for Me -> artist: Death Cab for Cutie; Matthew & Son -> artist: Massive Attack |
| turso-trigram-rerank | 400 | 281 | 70.2 | 9974 | Sad for Me -> album: Sad Songs for Dirty Lovers - The National; Matthew & Son -> album: St. Matthew Passion - Bach; Akademie K...; One Time -> album: Love in the Time of Science - Emilíana... |
| turso-trigram-bm25-one-index | 400 | 400 | 100.0 | 230356 | Janis Joplin -> artist: Janet Jackson; Sad for Me -> artist: Mechanical Me; Matthew & Son -> artist: Sonic Youth |
| turso-trigram-cut50-one-index | 400 | 400 | 100.0 | 46336 | Janis Joplin -> artist: Janet Jackson; Sad for Me -> artist: Mechanical Me; Matthew & Son -> artist: Sonic Youth |

## Best method

Best method: prefix-typo-anyletter-joined (86.2% overall), ahead of every other method on all 20 seeds (next: prefix-typo-anyletter, 85.9%).
