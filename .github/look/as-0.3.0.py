# Makes this copy say that it is 0.3.0, so that the public release is newer than it.
import glob
import re

for p in ['Cargo.toml', *glob.glob('crates/*/Cargo.toml')]:
    s = open(p, encoding='utf8').read()
    open(p, 'w', encoding='utf8').write(re.sub(r'^version = "[0-9.]+"', 'version = "0.3.0"', s, count=1, flags=re.M))
s = open('Cargo.lock', encoding='utf8').read()
s = re.sub(r'(name = "rillune[a-z-]*"\r?\nversion = )"[0-9.]+"', r'\g<1>"0.3.0"', s)
open('Cargo.lock', 'w', encoding='utf8').write(s)
