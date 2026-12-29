#!/usr/bin/env python3
"""Optional development check for the two documented JSON Schema input shapes."""
import copy
import json
from pathlib import Path

from jsonschema import Draft202012Validator

ROOT = Path(__file__).resolve().parents[1]


def read(path):
    return json.loads((ROOT / path).read_text(encoding="utf-8"))


policy_schema = read("schemas/policy-v1.schema.json")
snapshot_schema = read("schemas/snapshot-v1.schema.json")
Draft202012Validator.check_schema(policy_schema)
Draft202012Validator.check_schema(snapshot_schema)
policy = Draft202012Validator(policy_schema)
snapshot = Draft202012Validator(snapshot_schema)

original_policy = read("examples/empty-override/policy.json")
before = read("examples/empty-override/before.json")
after = read("examples/empty-override/after.json")
policy.validate(original_policy)
snapshot.validate(before)
snapshot.validate(after)

all_states = copy.deepcopy(original_policy)
all_states["checks"].append({"service": "web", "key": "BLANK_SETTING", "expect": "empty"})
policy.validate(all_states)
missing = copy.deepcopy(before)
missing["state"] = "missing"
missing["stages"]["container"] = []
missing["stages"]["interpolation"] = []
snapshot.validate(missing)

bad_policy = [
    {**original_policy, "schema_version": 2},
    {**original_policy, "checks": []},
    {**original_policy, "note": "synthetic"},
]
for key, value in (("expect", "unset"), ("key", "9BAD"), ("service", "web\n")):
    item = copy.deepcopy(original_policy)
    item["checks"][0][key] = value
    bad_policy.append(item)
for item in bad_policy:
    if policy.is_valid(item):
        raise AssertionError("invalid synthetic policy accepted")

bad_snapshots = [
    {**before, "schema_version": 2},
    {**before, "state": "unset"},
    {**before, "mode": "compare"},
]
for key, value in (("state", "unset"), ("selected", "true"), ("line", 0), ("file", None)):
    item = copy.deepcopy(before)
    item["stages"]["container"][0][key] = value
    bad_snapshots.append(item)
for item in bad_snapshots:
    if snapshot.is_valid(item):
        raise AssertionError("invalid synthetic snapshot accepted")

decorated = copy.deepcopy(before)
decorated["note"] = "synthetic-extra"
decorated["stages"]["extra"] = {"value": "synthetic-extra"}
decorated["stages"]["container"][0]["extra"] = "synthetic-extra"
decorated["stages"]["interpolation"][0]["extra"] = "synthetic-extra"
snapshot.validate(decorated)

print("JSON contract shapes validated: fixtures, all states, rejected cases, additive snapshot")
