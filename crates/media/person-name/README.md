# tape-person-name

Suggests last-name-first sort keys for two-part artist credits. Cargo generates
the Bloom filter from the checked-in extract. Builds work without network access.

## Forename data

[data/ssa-forenames.txt](data/ssa-forenames.txt) is derived from the U.S. Social
Security Administration's [national baby names data](https://catalog.data.gov/dataset/baby-names-from-social-security-card-applications-national-data),
published under [CC0 1.0](https://creativecommons.org/publicdomain/zero/1.0/).
The extract uses the [CC0 babynames 1.0.1 redistribution](https://cran.r-project.org/package=babynames)
of records for 1880–2017. The source [babynames.rda](https://github.com/hadley/babynames/blob/4391c25ea10b8b0589cdbab63067de3bc8b3a628/data/babynames.rda)
has SHA-256 `1d5c601fa3c5177f4d9edb4c8c2f08fddc8d9bf04372b8a40dc6aecf92bfa324`.

The extract sums the `n` column by `name` across all years and sexes, keeps
names with at least 20 recorded occurrences, and writes one sorted name per
line. The U.S. source and minimum count limit coverage of rare forenames
and names less common in the United States.
