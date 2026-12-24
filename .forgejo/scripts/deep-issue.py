# Opens or updates the one issue "Deep campaign: <suite> red" (called by the plan and summary jobs of deep-campaign.yml).
# Environment: TOKEN, API, REPO, SUITE, RUN_URL; NO_RESULT is the text used when the suite left no result line.
import json
import os
import urllib.request

api, repo, suite = os.environ["API"], os.environ["REPO"], os.environ["SUITE"]
def call(method, path, body=None):
    req = urllib.request.Request(api + path, method=method, data=json.dumps(body).encode() if body else None,
          headers={"Authorization": "token " + os.environ["TOKEN"], "Content-Type": "application/json"})
    with urllib.request.urlopen(req, timeout=60) as r:
        return json.load(r)
try:
    res = open(f"deep-out/{suite}.result").read().strip()
except OSError:
    res = os.environ.get("NO_RESULT") or "no result line (the job failed before the suite ended)"
title = f"Deep campaign: {suite} red"
text = f"{res}\n\nRun: {os.environ['RUN_URL']} (logs and fuzz artifacts are attached to the run)."
found, page = [], 1
while not found:
    batch = call("GET", f"/repos/{repo}/issues?state=open&type=issues&page={page}&limit=50")
    found = [i for i in batch if i["title"] == title]
    if len(batch) < 50:
        break
    page += 1
if found:
    call("POST", f"/repos/{repo}/issues/{found[0]['number']}/comments", {"body": text})
else:
    call("POST", f"/repos/{repo}/issues", {"title": title, "body": text + "\n\nFiled by the deep test campaign (devsys #2524)."})
