"""Canonical JSON: sorted keys, two-space indent, a final newline, finite numbers only.

Every JSON file in a bundle goes through `dumps`, so two exports of the same content give the
same bytes."""

import json
import math

_ROUND = 6  # decimal places; centimetres, so a hundredth of a micron


def normalize(value, where="$"):
    """`value` with tuples as lists, floats rounded and -0.0 as 0.0; refuses what JSON can't hold."""
    if isinstance(value, bool) or value is None or isinstance(value, (int, str)):
        return value
    if isinstance(value, float):
        return _number(value, where)
    if isinstance(value, dict):
        return {_key(k, where): normalize(v, "%s.%s" % (where, k)) for k, v in value.items()}
    if isinstance(value, (list, tuple)):
        return [normalize(v, "%s[%d]" % (where, i)) for i, v in enumerate(value)]
    raise ValueError("%s: a %s can't be written as JSON" % (where, type(value).__name__))


def dumps(value):
    """The canonical text of `value`."""
    return json.dumps(normalize(value), sort_keys=True, indent=2, ensure_ascii=False,
                      allow_nan=False) + "\n"


def _number(value, where):
    if not math.isfinite(value):
        raise ValueError("%s: %r is not a finite number" % (where, value))
    rounded = round(value, _ROUND)
    return 0.0 if rounded == 0 else rounded


def _key(key, where):
    if not isinstance(key, str):
        raise ValueError("%s: key %r is not a string" % (where, key))
    return key
