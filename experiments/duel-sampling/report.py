"""Aggregate paired seeds and generate a self-contained HTML report."""
import csv
import json
import math
import statistics
import sys
from collections import defaultdict
from pathlib import Path

bins = defaultdict(list)
totals = defaultdict(list)
for path in sorted(Path(sys.argv[1]).glob('*.csv')):
    rows = list(csv.reader(path.open()))
    assert len(rows) == 550
    for scenario, seed, policy, budget, draws, axis, end, *values in rows:
        key = (scenario, policy, int(budget), axis)
        order = float(values.pop())
        data = tuple(map(float, values))
        bins[key + (int(end),)].append(data)
        totals[key + (seed,)].append((int(end), int(draws), data, order))

def metrics(rows):
    n, seen, duels, sd, sq, covers, width, rank_cov, error, hits, decile, elo = map(sum, zip(*rows))
    return dict(sd=sd/n, rmse=math.sqrt(sq/n), coverage=100*covers/n,
                width=width/n, rankCov=100*rank_cov/n, mae=error/n,
                seen=100*seen/n, duels=duels/n, hits=hits, decile=decile/7, elo=elo)

def rounded(data):
    return {k:round(v, 4) for k,v in data.items()}

result = {}
for (scenario, policy, budget, axis, end), rows in sorted(bins.items()):
    key = f'{scenario}-{policy}-{budget}-{axis}'
    result.setdefault(key, {})[end] = rounded(metrics(rows))

paired = defaultdict(dict)
for (scenario, policy, budget, axis, seed), rows in totals.items():
    if axis != 'true':
        continue
    assert sum(row[0] for _,_,row,_ in rows) == 7000
    assert sum(row[2] for _,_,row,_ in rows) == 2*budget
    all_tracks = metrics([row for _,_,row,_ in rows])
    top = metrics([row for end,_,row,_ in rows if end<=100])
    paired[scenario, budget, policy][seed] = dict(
        order=rows[0][3], hits=all_tracks['hits'], decile=all_tracks['decile'], elo=all_tracks['elo'],
        seen=all_tracks['seen'], coverage=all_tracks['coverage'],
        rankCov=all_tracks['rankCov'], draws=100*rows[0][1]/budget,
        topSD=top['sd'], topWidth=top['width'], topError=top['mae'])

with open('summary.csv','w') as f:
    writer = csv.writer(f, lineterminator='\n')
    writer.writerow(['scenario','duels','picker','seeds',*next(iter(paired.values()))['1'],
                     'difference_vs_focused','ci95_low','ci95_high'])
    for (scenario,budget,policy), runs in sorted(paired.items()):
        avg = rounded({k:statistics.mean(r[k] for r in runs.values()) for k in runs['1']})
        base = paired[scenario,budget,'focused']
        diff = [r['hits']-base[s]['hits'] for s,r in runs.items()]
        delta = statistics.mean(diff)
        half = 1.96*statistics.stdev(diff)/math.sqrt(len(diff)) if len(diff)>1 else math.nan
        writer.writerow([scenario,budget,policy,len(runs),*avg.values(),round(delta,2),
                         round(delta-half,2),round(delta+half,2)])
        result[f'{scenario}-{policy}-{budget}'] = avg

template = Path('chart.html').read_text()
Path('report.html').write_text(template.replace('/*DATA*/',json.dumps(result,separators=(',',':')))
                              .replace('SEED_COUNT',str(len(runs))))
