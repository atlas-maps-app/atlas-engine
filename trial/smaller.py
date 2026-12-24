"""smaller.py: finds out what in a vertex program brings Mesa's compiler for Mali down.

    smaller.py try PROGRAM FILE.spv...            which of these can be made, on two GPUs
    smaller.py smaller PROGRAM FILE.spv OUT.spv SECONDS
                                                  takes away from FILE what can be taken away so that the compiler
                                                  still goes down with it, but not if it is to leave the program whole
PROGRAM is `phones`, which makes pipelines with the option --lab. With `fake` in its place nothing is made: what is
left only has to hold an instruction that a loop has (to try this script where there is no such driver)."""
import os, struct, subprocess, sys, time

LIBRARIES = '/usr/lib/aarch64-linux-gnu'
GPUS = {
    'G52': {'PAN_GPU_ID': '7212', 'PAN_I_WANT_A_BROKEN_VULKAN_DRIVER': '1', 'MESA_VK_VERSION_OVERRIDE': '1.1'},
    'G610': {'PAN_GPU_ID': 'a867'},
}

def settings(gpu, whole=False, more=''):
    env = dict(os.environ, **GPUS[gpu])
    env.update(ATLAS_VK_LIB=LIBRARIES + '/libvulkan_panfrost.so', LD_PRELOAD=LIBRARIES + '/libpanfrost_noop_drm_shim.so', MESA_SHADER_CACHE_DISABLE='true')
    how = [x for x in ('noidvs' if whole else '', more) if x]
    if how: env['BIFROST_MESA_DEBUG'] = ','.join(how)
    return env

def run(program, files, gpu, whole=False):
    """What is said of each file, up to the one that the process ends with."""
    r = subprocess.run([program, '--lab'] + files, env=settings(gpu, whole), stdout=subprocess.PIPE, stderr=subprocess.DEVNULL)
    said = {}
    for line in r.stdout.decode('utf8', 'replace').splitlines():
        part = line.split(' ', 2)
        if part[0] in ('whole', 'refused') and len(part) > 1: said[part[1]] = line
    return said, r.returncode

# ---------------------------------------------------------------- programs --
F, I, B, NULL = 22, 21, 20, 46
LABELS = {249: [1], 250: [2, 3], 247: [1], 246: [1, 2]}

def id_places(w):
    """Where the numbers of values are in an instruction (no types, results or labels)."""
    op = w[0] & 0xffff
    if op == 12: return range(5, len(w))
    if op in (81, 61): return [3]
    if op in (82, 79): return [3, 4]
    if op == 62: return [1, 2]
    if op == 245: return range(3, len(w), 2)
    if op in (250, 251): return [1]
    if op in (246, 247, 248, 249, 253, 255): return []
    return range(3, len(w))

def label_places(w):
    op = w[0] & 0xffff
    if op == 245: return range(4, len(w), 2)
    if op == 251: return [2] + list(range(4, len(w), 2))
    return LABELS.get(op, [])

def make(op, *words): return [((len(words) + 1) << 16) | op] + list(words)

class Program:
    def __init__(self, words=None):
        if words is None: return
        self.head = list(words[:5]); self.pre = []; self.blocks = []; at = 5; inside = False
        while at < len(words):
            n = words[at] >> 16; w = list(words[at:at + n]); at += n; op = w[0] & 0xffff
            if op == 54: inside = True; self.fn = w
            elif not inside: self.pre.append(w)
            elif op == 248: self.blocks.append({'id': w[1], 'phi': [], 'body': [], 'merge': None, 'end': None})
            elif op == 56: break
            elif op == 245: self.blocks[-1]['phi'].append(w)
            elif op in (246, 247): self.blocks[-1]['merge'] = w
            elif op in (249, 250, 251, 253, 255): self.blocks[-1]['end'] = w
            else: self.blocks[-1]['body'].append(w)
        self.types = {w[1]: w for w in self.pre if 19 <= (w[0] & 0xffff) <= 33}
        self.type_of = {w[2]: w[1] for w in self.pre if (w[0] & 0xffff) in (1, 41, 42, 43, 44, 46, 59)}
        for b in self.blocks:
            for w in b['phi'] + b['body']:
                if (w[0] & 0xffff) != 62: self.type_of[w[2]] = w[1]
    def copy(self):
        p = Program(); p.head = list(self.head); p.pre = list(self.pre); p.fn = self.fn
        p.blocks = [dict(b, phi=list(b['phi']), body=list(b['body'])) for b in self.blocks]
        p.types = self.types; p.type_of = dict(self.type_of); return p
    def words(self):
        out = list(self.head)
        for w in self.pre: out += w
        out += self.fn
        for b in self.blocks:
            out += make(248, b['id'])
            for w in b['phi'] + b['body']: out += w
            if b['merge']: out += b['merge']
            out += b['end']
        return out + make(56)
    def new_id(self):
        self.head[3] += 1; return self.head[3] - 1
    def size(self): return sum(len(b['phi']) + len(b['body']) for b in self.blocks)

    def with_free_values(self):
        """Loads something of every type that values have, where the program begins."""
        p = self.copy(); first = p.blocks[0]; new = []; free = {}
        def add(op, t, *rest):
            i = p.new_id(); new.append(make(op, t, i, *rest)); p.type_of[i] = t; return i
        kinds = {}
        for t, w in p.types.items():
            op = w[0] & 0xffff
            if op == 22: kinds['f'] = t
            if op == 21: kinds['i' if w[3] else 'u'] = t
            if op == 20: kinds['b'] = t
            if op == 23: kinds[('v', w[2], w[3])] = t
        # The first two of the pushed numbers: a vec4 that is there already as something to load.
        loads = [w for b in p.blocks for w in b['body'] if (w[0] & 0xffff) == 61]
        four = kinds[('v', kinds['f'], 4)]
        pushed = next(w for w in loads if w[1] == four)
        chain = next((w for b in p.blocks for w in b['body'] if w[0] & 0xffff == 65 and w[2] == pushed[3]), None)
        i = p.new_id(); new.append(make(65, chain[1], i, *chain[3:])); p.type_of[i] = chain[1]
        x = add(61, four, i); parts = [add(81, kinds['f'], x, k) for k in range(4)]
        free[kinds['f']] = parts[0]
        for k, op in (('i', 110), ('u', 109)):
            if k in kinds: free[kinds[k]] = add(op, kinds[k], parts[1])
        free[kinds['b']] = add(184, kinds['b'], parts[0], parts[1])
        for k, t in kinds.items():
            if isinstance(k, tuple) and k[1] in free:
                free[t] = x if t == four else add(80, t, *([free[k[1]]] * k[2]))
        first['body'] = new + first['body']; p.free = free
        return p

    def replaced(self, table):
        """Every use of a number in `table` is one of what it stands for there."""
        def last(i):
            seen = set()
            while i in table and i not in seen: seen.add(i); i = table[i]
            return i
        p = self.copy()
        def change(w):
            places = [k for k in id_places(w) if w[k] in table]
            if not places: return w
            w = list(w)
            for k in places: w[k] = last(w[k])
            return w
        for b in p.blocks:
            b['phi'] = [change(w) for w in b['phi'] if w[2] not in table]
            b['body'] = [change(w) for w in b['body'] if (w[0] & 0xffff) == 62 or w[2] not in table]
            b['end'] = change(b['end'])
        return p.without_unused()

    def without_unused(self):
        p = self.copy()
        while True:
            used = set()
            for b in p.blocks:
                for w in b['phi'] + b['body'] + [b['end']]:
                    own = w[2] if (w[0] & 0xffff) not in (62, 249, 250, 251, 253, 255) else None
                    used.update(w[k] for k in id_places(w) if w[k] != own)
            n = p.size()
            for b in p.blocks:
                b['phi'] = [w for w in b['phi'] if w[2] in used]
                b['body'] = [w for w in b['body'] if (w[0] & 0xffff) == 62 or w[2] in used]
            if p.size() == n: return p

    def reached(self):
        """Without the blocks that nothing leads to any more, and with the right ones in phis."""
        p = self.copy(); by = {b['id']: b for b in p.blocks}
        after = lambda b: [b['end'][k] for k in label_places(b['end'])]
        seen, todo = set(), [p.blocks[0]['id']]
        while todo:
            i = todo.pop()
            if i in seen: continue
            seen.add(i); todo += after(by[i])
        needed = {b['merge'][k] for b in p.blocks if b['id'] in seen and b['merge'] for k in label_places(b['merge'])}
        blocks = []
        for b in p.blocks:
            if b['id'] in seen: blocks.append(b)
            elif b['id'] in needed:
                if any(b['id'] == q['merge'][2] for q in p.blocks if q['id'] in seen and q['merge'] and (q['merge'][0] & 0xffff) == 246):
                    return None # (a loop that never comes round needs its last block to go back)
                blocks.append({'id': b['id'], 'phi': [], 'body': [], 'merge': None, 'end': make(255)})
        p.blocks = blocks
        before = {b['id']: set() for b in blocks}
        for b in blocks:
            for i in after(b): before[i].add(b['id'])
        for b in blocks:
            phis = []
            for w in b['phi']:
                pairs = [x for k in range(3, len(w), 2) if w[k + 1] in before[b['id']] for x in (w[k], w[k + 1])]
                if pairs: phis.append(make(245, w[1], w[2], *pairs))
            b['phi'] = phis
        return p

    def one_way(self, which):
        """Block and side: every branch in `which` always goes to that side."""
        p = self.copy()
        for b in p.blocks:
            if b['id'] in which:
                side = which[b['id']]
                if b['merge'] and (b['merge'][0] & 0xffff) == 246 and b['end'][2 + side] != b['merge'][1]: return None
                b['end'] = make(249, b['end'][2 + side]); b['merge'] = None
        p = p.reached()
        return p and p.lone_phis()

    def lone_phis(self):
        """A phi of one value is that value."""
        table = {w[2]: w[3] for b in self.blocks for w in b['phi'] if len(w) == 5}
        return self.replaced(table).joined()

    def joined(self):
        """A block that only one leads to, which leads nowhere else, is a part of that."""
        p = self.copy()
        while True:
            to = {}
            for b in p.blocks:
                for k in label_places(b['end']): to.setdefault(b['end'][k], []).append(b['id'])
            merges = {b['merge'][k] for b in p.blocks if b['merge'] for k in label_places(b['merge'])}
            by = {b['id']: b for b in p.blocks}
            for b in p.blocks:
                if (b['end'][0] & 0xffff) == 249 and not b['merge']:
                    n = b['end'][1]
                    if n != b['id'] and to[n] == [b['id']] and n not in merges and not by[n]['phi']:
                        c = by[n]; b['body'] = b['body'] + c['body']; b['merge'] = c['merge']; b['end'] = c['end']
                        p.blocks.remove(c)
                        for d in p.blocks:
                            d['phi'] = [[n and (b['id'] if k >= 4 and k % 2 == 0 and x == n else x) for k, x in enumerate(w)] for w in d['phi']]
                        break
            else: return p

# --------------------------------------------------------------- what to try --
def stores(p):
    def without(which):
        q = p.copy()
        for b in q.blocks: b['body'] = [w for k, w in enumerate(b['body']) if (b['id'], k) != which]
        return q.without_unused()
    return [lambda s=(b['id'], k): without(s) for b in p.blocks for k, w in enumerate(b['body']) if (w[0] & 0xffff) == 62]

def branches(p):
    all = [b for b in p.blocks if (b['end'][0] & 0xffff) == 250]
    return [lambda b=b, side=side: p.one_way({b['id']: side}) for b in all for side in (0, 1)]

def in_parts(p, size):
    values = [w for b in p.blocks for w in b['phi'] + b['body'] if (w[0] & 0xffff) not in (62, 65) and w[2] not in p.free.values() and w[1] in p.free]
    return [values[k:k + size] for k in range(0, len(values), size)][::-1]

def values(size): return lambda p: [lambda part=part: p.replaced({w[2]: p.free[w[1]] for w in part}) for part in in_parts(p, size)]

def operands(size):
    def of(w, p):
        if (w[0] & 0xffff) == 245: return None
        return next((w[k] for k in id_places(w) if p.type_of.get(w[k]) == w[1]), None)
    def table(part, p): return {w[2]: of(w, p) for w in part if of(w, p) is not None}
    return lambda p: [lambda part=part: p.replaced(table(part, p)) for part in in_parts(p, size) if table(part, p)]

STEPS = [('stores', stores)] + [('values, %d at a time' % n, values(n)) for n in (256, 128, 64, 32)] + [('branches', branches)] + \
        [('values, %d at a time' % n, values(n)) for n in (16, 8)] + [('operands, 8 at a time', operands(8))] + \
        [('values, %d at a time' % n, values(n)) for n in (4, 2, 1)] + [('operands, %d at a time' % n, operands(n)) for n in (4, 2, 1)] + [('branches', branches)]

def nulls(p):
    """In the place of what is left: nothing at all."""
    for b in p.blocks:
        for w in b['phi'] + b['body']:
            if (w[0] & 0xffff) in (62, 65) or w[1] not in p.free or w[2] in p.free.values(): continue
            def one(w=w):
                q = p.copy(); i = q.new_id(); q.pre.append(make(NULL, w[1], i)); q.type_of[i] = w[1]
                return q.replaced({w[2]: i})
            yield one

def smaller(program, file, out, seconds):
    began = time.time(); words = struct.unpack('<%dI' % (os.path.getsize(file) // 4), open(file, 'rb').read())
    p = Program(words).with_free_values(); free = p.free; p = p.without_unused(); p.free = free
    # (What is not used is gone now, so what is free is put back when it is needed.)
    full = Program(words).with_free_values(); start = [w for w in full.blocks[0]['body'][:full_count(full)]]
    p = full; tries = [0, 0]
    folder = os.path.dirname(os.path.abspath(out)); seen = set()
    def keep_free(q):
        """Puts back what is free, if it has been taken out as unused."""
        have = {w[2] for w in q.blocks[0]['body'] if (w[0] & 0xffff) != 62}
        q.blocks[0]['body'] = [w for w in start if w[2] not in have] + q.blocks[0]['body']
        order = {w[2]: k for k, w in enumerate(start)}
        first = sorted([w for w in q.blocks[0]['body'] if (w[0] & 0xffff) != 62 and w[2] in order], key=lambda w: order[w[2]])
        q.blocks[0]['body'] = first + [w for w in q.blocks[0]['body'] if (w[0] & 0xffff) == 62 or w[2] not in order]
        q.free = free; return q
    def goes_down(candidates):
        """The first of them with which the compiler goes down unless it is to leave the program whole."""
        at = 0
        while at < len(candidates):
            files = []
            for k in range(at, min(at + 40, len(candidates))):
                name = '%s/c%d.spv' % (folder, k - at); w = candidates[k].words(); open(name, 'wb').write(struct.pack('<%dI' % len(w), *w)); files.append(name)
            if program == 'fake':
                bad = next((k for k, f in enumerate(files) if fake(f)), None); tries[0] += len(files)
            else:
                said, code = run(program, files, 'G52'); tries[0] += len(files); tries[1] += 1
                bad = next((k for k, f in enumerate(files) if f not in said), None)
                if bad is not None:
                    alone, _ = run(program, [files[bad]], 'G52', whole=True); tries[1] += 1
                    if not alone.get(files[bad], '').startswith('whole'): at += bad + 1; continue
            if bad is not None: return at + bad
            at += len(files)
        return None
    print('begins with %d instructions' % (p.size() - len(start)), flush=True)
    if goes_down([p]) is None: print('and that is nothing that it goes down with'); return
    late = lambda: time.time() - began > seconds
    def store():
        w = p.words(); open(out, 'wb').write(struct.pack('<%dI' % len(w), *w))
    again = True
    while again and not late():
        again = False
        for what, making in STEPS + [('nothing in the place of one', lambda p: list(nulls(p)))]:
            while not late():
                candidates = []
                for one in making(p):
                    q = one()
                    if q is None: continue
                    q = keep_free(q); key = tuple(q.words())
                    if key in seen or q.size() + len(q.blocks) >= p.size() + len(p.blocks): continue
                    seen.add(key); candidates.append(q)
                found = goes_down(candidates)
                if found is None: break
                p = candidates[found]; again = True; store()
                print('%5.0f s, %d tries in %d runs: %s: %d instructions in %d blocks' % (time.time() - began, tries[0], tries[1], what, p.size() - len(start), len(p.blocks)), flush=True)
    p = p.without_unused(); w = p.words(); open(out, 'wb').write(struct.pack('<%dI' % len(w), *w))
    print('ends with %d instructions in %d blocks, after %.0f s' % (p.size(), len(p.blocks), time.time() - began))

def full_count(p):
    """How many instructions of the first block only make what is free."""
    ids = set(p.free.values()); last = max(k for k, w in enumerate(p.blocks[0]['body']) if (w[0] & 0xffff) != 62 and w[2] in ids)
    return last + 1

def fake(file):
    """Stands in for a compiler that goes down with a program that has a loop, and in it a product of two numbers."""
    words = struct.unpack('<%dI' % (os.path.getsize(file) // 4), open(file, 'rb').read()); p = Program(words)
    val = os.environ.get('VAL')
    if val and subprocess.run([val, '--target-env', 'vulkan1.1', file], stdout=subprocess.DEVNULL).returncode != 0:
        sys.exit('NOT VALID: ' + file)
    return any(b['merge'] and (b['merge'][0] & 0xffff) == 246 for b in p.blocks) and any((w[0] & 0xffff) == 133 for b in p.blocks for w in b['body'])

def main():
    way, program, *rest = sys.argv[1:]
    if way == 'try':
        for gpu in GPUS:
            for file in rest:
                name = os.path.basename(file)
                said, code = run(program, [file], gpu)
                print('%-5s %-18s %s' % (gpu, name, said[file].split(' ', 2)[2] if file in said else 'GOES DOWN (%d)' % code), flush=True)
                if file not in said:
                    said, code = run(program, [file], gpu, whole=True)
                    print('%-5s %-18s left whole: %s' % (gpu, name, said[file].split(' ', 2)[2] if file in said else 'GOES DOWN (%d)' % code), flush=True)
    else: smaller(program, rest[0], rest[1], float(rest[2]))
main()
