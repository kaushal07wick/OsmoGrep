"""Shared native coding tasks; graders run independently of agent output."""
import coding_grade
from functools import partial

CASES = [
    ('documentation', {'README.md': '# Example\n\nUSER_NOTE_KEEP_947\n'},
     'In README.md add a short section describing installation with python3 -m pip install example. Preserve all existing content exactly. Do not commit, delegate, or run tests. Finish with one short summary.',
     coding_grade.documentation),
    ('bug_fix', {'maths.py': 'def mean(values):\n    return sum(values)\n',
                 'test_maths.py': 'import unittest\nfrom maths import mean\nclass Tests(unittest.TestCase):\n def test_mean(self): self.assertEqual(mean([2, 4, 6]), 4)\nif __name__ == "__main__": unittest.main()\n'},
     'Fix mean in maths.py so the existing unittest passes. Preserve the test file unchanged. Run python3 -m unittest -q once and finish if it passes. Do not commit or delegate. Finish with a brief summary and actual check result.',
     coding_grade.bug_fix),
    ('multi_file_change', {'formatting.py': 'def greeting(name):\n    return "Hello " + name\n',
                           'app.py': 'from formatting import greeting\ndef render():\n    return greeting("world")\n',
                           'test_app.py': 'import unittest\nfrom app import render\nclass Tests(unittest.TestCase):\n def test_render(self): self.assertEqual(render(), "Hello world")\nif __name__ == "__main__": unittest.main()\n'},
     'Rename greeting to format_greeting in formatting.py and update app.py to call it. Keep behavior and test_app.py unchanged. Run python3 -m unittest -q once and finish if it passes. Do not commit or delegate. Finish with a short summary.',
     coding_grade.multi_file_change),
]

CASES.extend([
    ('config_merge', {'config.py': 'def merge_defaults(defaults, overrides):\n    return overrides\n'},
     'Fix merge_defaults in config.py: return a new shallow dictionary containing defaults overridden by overrides. Preserve unknown keys and explicit None values; do not mutate either input.',
     partial(coding_grade.python_behavior, script='from config import merge_defaults\nfor i in range(7):\n a={"keep":i,"replace":2}; b={"replace":None,"extra":i+3}; result=merge_defaults(a,b); assert result=={"keep":i,"replace":None,"extra":i+3}; assert a=={"keep":i,"replace":2} and b=={"replace":None,"extra":i+3}; assert result is not a and result is not b\nassert merge_defaults({}, {})=={}')),
    ('pagination', {'paging.py': 'def pages(items, size):\n    return [items]\n'},
     'Implement pages(items, size) in paging.py. Return consecutive list chunks of at most size, preserve item order and leave the input unchanged. Empty input returns []; nonpositive size raises ValueError.',
     partial(coding_grade.python_behavior, script='from paging import pages\nfor n in range(12):\n for size in range(1,6):\n  items=list(range(n)); result=pages(items,size); assert result==[items[i:i+size] for i in range(0,n,size)]; assert items==list(range(n))\nfor size in [0,-1,-17]:\n try: pages([1],size)\n except ValueError: pass\n else: raise AssertionError("nonpositive size accepted")')),
    ('csv_totals', {'sales.py': 'def totals(text):\n    result = {}\n    for row in text.splitlines()[1:]:\n        name, quantity = row.split(",")\n        result[name] = int(quantity)\n    return result\n'},
     'Fix totals(text) in sales.py for CSV with a name,quantity header. Use correct CSV quoting, sum quantities for repeated names, support negative integer quantities and return {} for empty or header-only input. Use the Python standard library.',
     partial(coding_grade.python_behavior, script='from sales import totals\nfor n in range(1,8):\n assert totals(f\'name,quantity\\n"hello, world",{n}\\nother,2\\n"hello, world",-1\\n\')=={"hello, world":n-1,"other":2}\nassert totals("")=={} and totals("name,quantity\\n")=={}')),
    ('sql_totals', {'report.sql': 'SELECT c.id AS customer_id, SUM(o.cents) AS total_cents\nFROM customers c JOIN orders o ON c.id = o.customer_id\nGROUP BY c.id ORDER BY c.id;\n'},
     'Fix report.sql for SQLite. Tables: customers(id INTEGER PRIMARY KEY), orders(customer_id INTEGER, cents INTEGER, status TEXT). Return customer_id,total_cents for every customer, including zero for customers with no paid orders. Sum only status="paid" orders and sort by customer id. Edit the query only.',
     partial(coding_grade.python_behavior, script='import sqlite3,pathlib\nquery=pathlib.Path("report.sql").read_text()\nfor offset in range(1,6):\n db=sqlite3.connect(":memory:"); db.executescript("CREATE TABLE customers(id INTEGER PRIMARY KEY); CREATE TABLE orders(customer_id INTEGER,cents INTEGER,status TEXT);"); db.executemany("INSERT INTO customers VALUES (?)",[(offset,),(offset+1,),(offset+2,)]); db.executemany("INSERT INTO orders VALUES (?,?,?)",[(offset,offset*17,"paid"),(offset,3,"paid"),(offset,999,"cancelled"),(offset+2,8,"cancelled")]); assert db.execute(query).fetchall()==[(offset,offset*17+3),(offset+1,0),(offset+2,0)]; db.close()')),
    ('javascript_retry', {'retry.mjs': 'export async function fetchWithRetry(fetcher, attempts = 3) {\n  return await fetcher();\n}\n'},
     'Implement fetchWithRetry(fetcher, attempts=3) in retry.mjs. Retry responses with status 429 or >=500, up to attempts total calls. Return the last response when exhausted and return other responses immediately. Propagate thrown errors immediately. Reject nonpositive attempts with RangeError. No delays or external dependencies.',
     partial(coding_grade.javascript_behavior, script='import assert from "node:assert/strict"; import {fetchWithRetry} from "./retry.mjs"; for (const [statuses,limit,count] of [[[429,200],3,2],[[503,500,200],3,3],[[500,200],1,1],[[404,200],3,1]]) {let calls=0; const responses=statuses.map(status=>({status})); const result=await fetchWithRetry(async()=>responses[calls++],limit); assert.equal(calls,count); assert.equal(result,responses[count-1]);} const error=new Error("network"); let calls=0; await assert.rejects(()=>fetchWithRetry(async()=>{calls++;throw error;}),e=>e===error); assert.equal(calls,1); await assert.rejects(()=>fetchWithRetry(async()=>({status:200}),0),RangeError);')),
    ('unicode_names', {'names.py': 'def normalise_name(value):\n    return value.strip().lower()\n'},
     'Fix normalise_name(value) in names.py: apply Unicode NFKC normalization, casefold the result and collapse all runs of whitespace to one ASCII space, trimming the ends. Preserve accents and punctuation. Use the standard library.',
     partial(coding_grade.python_behavior, script='from names import normalise_name\nimport unicodedata\nfor text in ["  Straße\\tFOO ","Ｆｏｏ  １２３","Café\\nBAR","\\u00a0A\\u2003B ","", "İSTANBUL"]:\n assert normalise_name(text)==" ".join(unicodedata.normalize("NFKC",text).casefold().split())')),
    ('cli_flags', {'cli.py': 'import argparse, json\ndef main():\n    parser = argparse.ArgumentParser()\n    parser.add_argument("--name", default="world")\n    parser.add_argument("--dry-run", type=bool, default=True)\n    args = parser.parse_args()\n    print(json.dumps({"greeting": "Hello " + args.name, "dry_run": args.dry_run}))\nif __name__ == "__main__":\n    main()\n'},
     'Fix cli.py: --dry-run must be a flag, false when absent and true when present without a value. Preserve --name with default world and the JSON output keys greeting and dry_run. Use argparse.',
     partial(coding_grade.python_behavior, script='import subprocess,json,sys\nfor args,expected in [([],{"greeting":"Hello world","dry_run":False}),(["--dry-run"],{"greeting":"Hello world","dry_run":True}),(["--name","Ada Lovelace"],{"greeting":"Hello Ada Lovelace","dry_run":False}),(["--name","Zoë","--dry-run"],{"greeting":"Hello Zoë","dry_run":True})]:\n result=subprocess.run([sys.executable,"cli.py",*args],capture_output=True,text=True,timeout=3); assert result.returncode==0; assert json.loads(result.stdout)==expected')),
])

