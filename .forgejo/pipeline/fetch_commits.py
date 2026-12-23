"""Write the commit records of a pull request to a file, page after page (devsys issues 2487, 2504, 2509).
Runs in the published-text check from the BASE branch, so the change under review cannot edit the loop.
Environment: TOKEN, API, REPO, PR. Argument: output path. Exit 1 (fail closed) on a failed fetch, a page that repeats the one before
(the server ignores `page`), or more than 100 pages."""
import json
import os
import ssl
import sys
import urllib.request

LIMIT = 100


def tls_context():
    """The trust store curl uses in the step: the bundle named by CURL_CA_BUNDLE or SSL_CERT_FILE when set, else the system default
    (devsys#2512: urllib's default context must not reject what the step's curl accepts).
    SSL_CERT_FILE is also read by OpenSSL's default context; it is named here on purpose so the order is explicit and tested:
    CURL_CA_BUNDLE wins, as with curl."""
    bundle = os.environ.get("CURL_CA_BUNDLE") or os.environ.get("SSL_CERT_FILE")
    return ssl.create_default_context(cafile=bundle) if bundle else ssl.create_default_context()


def fetch(url, token):
    req = urllib.request.Request(url, headers={"Authorization": "token " + token})
    with urllib.request.urlopen(req, timeout=60, context=tls_context()) as r:
        return json.load(r)


def main(out):
    token, api, repo, pr = (os.environ[k] for k in ("TOKEN", "API", "REPO", "PR"))
    commits, prev = [], []
    page = 1
    while True:
        cur = fetch("%s/repos/%s/pulls/%s/commits?limit=50&page=%d" % (api, repo, pr, page), token)
        if not cur:
            break
        if [c.get("sha") for c in cur] == [c.get("sha") for c in prev]:
            print("published-text: the server repeated a page of commits (it ignores page); failing closed")
            return 1
        if page > LIMIT:
            print("published-text: more than 100 pages of commits; failing closed")
            return 1
        commits += cur
        prev = cur
        page += 1
    with open(out, "w") as f:
        json.dump(commits, f)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1]))
