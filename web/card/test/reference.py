"""Read-only oracle for Node tests, using the existing Python writer."""
import importlib.util
import json
from pathlib import Path
import sys

ROOT = Path(__file__).resolve().parents[3]
SPEC = importlib.util.spec_from_file_location('reference_writer', ROOT / 'scripts/rev2/make_games_index.py')
writer = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = writer
SPEC.loader.exec_module(writer)

if sys.argv[1] == 'choices':
    art = Path('/srv/storage/gamebub/fpga/gb419/thumbs')
    card = Path('/srv/storage/gamebub/fpga/gb419/idx2/card')
    cores = writer.read_cores(card)
    games, _ = writer.scan_games(card, cores)
    listings = {p.parent.name: p.read_text().splitlines() for p in art.glob('*/Named_Boxarts.txt')}
    cases = []
    for game in games:
        system = writer.art_system(game, cores)
        names = listings.get(system, [])
        cases.append([system, game.path.stem, writer.art_choices(game.path.stem, names)])
    print(json.dumps({'listings': listings, 'cases': cases}))
elif sys.argv[1] == 'index':
    card = Path(sys.argv[2])
    cores = writer.read_cores(card)
    games, skipped = writer.scan_games(card, cores)
    writer.set_titles(games, cores, writer.SERIES)
    table = writer.read_genres()
    for game in games:
        game.genres, game.arcade = writer.game_genres(game.relative, cores[game.core], table)
    print(json.dumps({'index': writer.make_index(games, cores).hex(), 'skipped': skipped,
                      'titles': [g.title for g in games], 'paths': [g.relative for g in games]}))
