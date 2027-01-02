"""Serves a folder, for scripts/serve.sh. Below /breaks/, every second answer stops halfway, beginning with the first.

    python3 scripts/serve.py 8000 dist/site
"""
import functools
import http.server
import sys

asked = {}


class Site(http.server.SimpleHTTPRequestHandler):
    breaks = False

    def do_GET(self):
        self.breaks = False
        if self.path.startswith("/breaks/"):
            asked[self.path] = asked.get(self.path, 0) + 1
            self.breaks = asked[self.path] % 2 == 1
            self.path = self.path[len("/breaks"):]
        super().do_GET()

    def copyfile(self, source, out):
        if self.breaks:
            whole = source.read()
            out.write(whole[: len(whole) // 2])
        else:
            super().copyfile(source, out)


http.server.ThreadingHTTPServer(("", int(sys.argv[1])), functools.partial(Site, directory=sys.argv[2])).serve_forever()
