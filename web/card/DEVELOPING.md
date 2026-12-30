# Working on the setup page

This is for people who want to change the page's code. To use the page you do not need any of it; see [README.md](README.md).

The page is plain files, with no build step. A browser does not load it from a double-clicked file, so serve it with
`python3 web/card/serve.py 8000` and open <http://localhost:8000>; the server listens only on your own computer.

The version is in `package.json`. After changing any JavaScript give it a new one with
`node web/card/set-version.mjs 1.0.1`, so that browsers do not keep the old files. The checks run with
`node --test web/card/test/`; they make the same list as `scripts/rev2/make_games_index.py`, byte for byte, on test
cards. The comparison with real covers, `test/compare_with_script.py`, needs Python with Pillow and a copy of a card,
and its paths are those of my computer; change them at the top of the file.
