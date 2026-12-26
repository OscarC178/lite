#!/usr/bin/env python3
"""prod8: run stress.py with its profiles and logs under prod8/tmp/run (not app/run) and
units named lite-p8-*. usage: SEED=N python3 stress_wrap.py SECONDS"""
import os, runpy, sys
HERE = os.path.dirname(os.path.realpath(__file__))
os.environ.setdefault('LITE_TEST_UNIT_PREFIX', 'lite-p9')
sys.path.insert(0, os.path.join(HERE, '..', 'app', 'tests'))
import lite  # noqa: E402
lite.RUN = os.path.join(HERE, '..', 'tmp', 'run')
os.makedirs(lite.RUN, exist_ok=True)
sys.argv = [os.path.join(HERE, 'stress.py')] + sys.argv[1:]
runpy.run_path(sys.argv[0], run_name='__main__')
