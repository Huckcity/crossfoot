#!/usr/bin/env python3
"""Print Arelle's validation log for one filing (for checking individual differences).

usage: arelle_log.py FILE [--skip-info]
"""
import sys

from arelle import Cntlr

c = Cntlr.Cntlr(logFileName="logToPrint")
c.webCache.workOffline = False
mx = c.modelManager.load(sys.argv[1])
c.modelManager.validate()
print("ERRORS", mx.errors)
