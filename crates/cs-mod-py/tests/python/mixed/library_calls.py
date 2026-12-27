import time, datetime, random, math, itertools, functools, collections, string, json, re, dataclasses, enum, contextlib, copy, heapq, operator, statistics, textwrap, typing, abc, bisect
def safe(f, *a, **k):
    try: return f(*a, **k)
    except Exception as e: return f"{type(e).__name__}: {e}"
S = safe
print(S(time.strftime, "%Y-%m-%d %H:%M:%S", time.gmtime(0)), S(lambda: time.strftime("%j %U %A %B %p %I %y %%", time.gmtime(86400 * 45))), time.gmtime(1e9).tm_hour, time.time() > 1.7e9, time.monotonic() <= time.monotonic(), type(time.perf_counter()).__name__)
D = datetime.datetime; print(D(2024, 5, 6, 7, 8, 9), repr(D(2024, 5, 6)), D(2024, 5, 6).weekday(), D(2024, 5, 6).isoweekday(), D.strptime("2024-01-02 03:04", "%Y-%m-%d %H:%M"), D(2024, 1, 1) - D(2023, 1, 1), D(2024, 1, 1).timestamp() == D(2024, 1, 1).timestamp(), D(2024, 1, 31).replace(month=3), S(D, 2024, 2, 30), D(2024, 1, 1) < D(2024, 1, 2), D(2024, 1, 1, tzinfo=datetime.timezone.utc).isoformat(), D.fromtimestamp(0, datetime.timezone.utc), datetime.timedelta(minutes=90), str(datetime.timedelta(seconds=-1)), datetime.timedelta(1) / 2, datetime.timedelta(hours=1).seconds, datetime.date.fromisoformat("2024-02-29").timetuple().tm_yday, datetime.time(1, 2).strftime("%H.%M"), f"{D(2024, 5, 6):%d/%m}")
random.seed(5); print(random.randint(1, 100), random.choice("abc"), random.choices([1, 2, 3], weights=[5, 1, 1], k=5), random.sample(range(100), 3), round(random.uniform(1, 2), 6), random.random(), random.randrange(0, 10, 3), random.gauss(0, 1), random.getrandbits(8), S(random.choice, []), S(random.randint, 5, 1), S(random.sample, [1], 2)); l = [1, 2, 3, 4, 5]; random.shuffle(l); print(l, random.triangular(0, 1, 0.5), random.expovariate(2), random.normalvariate(1, 2))
random.seed("abc"); print(random.random(), random.randint(0, 10**20)); random.seed(1.5); print(random.random())
print(math.hypot(3, 4), math.dist((0, 0), (3, 4)), math.gcd(12, 18), math.lcm(4, 6), math.comb(5, 2), math.perm(5, 2), math.prod([1, 2, 3]), math.isclose(0.1 + 0.2, 0.3), math.copysign(1, -0.0), math.fmod(-7, 3), math.remainder(7, 4), math.atan2(1, 1), math.radians(180), math.tau, math.e, math.inf, math.nan, math.floor(-1.5), math.ceil(1.2), math.exp2(3), math.cbrt(27), math.fsum([0.1] * 10), S(math.sqrt, -1), S(math.floor, math.inf), S(math.factorial, -1), S(math.factorial, 1.5), math.log(8, 2), math.log1p(0), math.nextafter(1, 2), math.ulp(1.0))
I = itertools; print(list(I.islice(I.count(5, 2), 3)), list(I.takewhile(lambda x: x < 3, [1, 2, 3, 1])), list(I.dropwhile(lambda x: x < 3, [1, 2, 3, 1])), list(I.compress("abc", [1, 0, 1])), list(I.starmap(pow, [(2, 3)])), list(I.combinations("abc", 2)), list(I.permutations([1, 2, 3], 2))[:3], list(I.product("ab", repeat=2))[:3], list(I.combinations_with_replacement("ab", 2)), list(I.repeat(1, 2)), [list(x) for x in I.tee([1, 2])], list(I.filterfalse(None, [0, 1])), list(I.islice("abcdef", 1, 5, 2)), list(I.accumulate([1, 2, 3], initial=10)))
F = functools; print(F.reduce(operator.add, [1, 2, 3], 10), F.partial(int, base=2)("101"), S(F.reduce, max, []), sorted([3, 1], key=F.cmp_to_key(lambda a, b: a - b)))
@F.lru_cache(maxsize=2)
def sq(x): return x * x
sq(1); sq(1); sq(2); sq(3); print(sq.cache_info(), sq.cache_clear(), sq.cache_info().hits)
@F.singledispatch
def kind(x): return "obj"
@kind.register(int)
def _(x): return "int"
@kind.register(list)
def _(x): return "list"
print(kind(1), kind([]), kind("s"), kind(True))
class CP:
    @F.cached_property
    def v(self): print("calc"); return 5
c = CP(); print(c.v, c.v)
C = collections; dq = C.deque([1, 2, 3], maxlen=3); dq.append(4); dq.appendleft(0); dq.rotate(1); print(dq, dq.pop(), dq.popleft(), len(dq), dq.maxlen, list(dq), S(C.deque().pop)); cn = C.Counter("abracadabra"); print(cn, cn["z"], cn.most_common(1), sum(cn.values()), sorted(cn.elements())[:4], cn.total()); cn.subtract("aaa"); cn.update(["b"]); print(cn["a"], cn["b"]); P = C.namedtuple("P", "x y", defaults=[5]); p = P(1); print(p, p.x, p._replace(x=3), P._fields, p + (1,), S(P), S(P, 1, 2, 3), P(**{"x": 1, "y": 2})); dd = C.defaultdict(lambda: C.defaultdict(int)); dd["a"]["b"] += 1; print({k: dict(v) for k, v in dd.items()}, C.defaultdict(list))
print(string.Template("$a ${b}c $$").substitute(a=1, b=2), string.Template("$z").safe_substitute(), S(lambda: string.Template("$z").substitute()), string.punctuation, string.digits, string.hexdigits, string.Formatter().format("{0}", 1) if hasattr(string, "Formatter") else 1)
J = json; print(J.dumps({1: 2, None: 3, True: 4, 1.5: 5}), J.dumps("é", ensure_ascii=False), J.dumps([]), J.dumps({}, indent=1), J.dumps([[], {}], indent=1), J.dumps((1, 2)), J.dumps(float("inf")), S(J.dumps, {1, 2}), S(J.dumps, {(1, 2): 1}), J.loads("[1.0, 1, 1e2, -0, true, null]"), S(J.loads, ""), S(J.loads, "[1,]"), S(J.loads, "[1] x"), S(J.loads, "{\"a\" 1}"), S(J.loads, "nul"), J.loads('"\\ud83d\\ude00"'), J.loads(" 5 "), J.dumps({"a": 1}, default=str), J.dumps(datetime.date(2024, 1, 1), default=str), J.loads("{}", object_hook=lambda d: 5))
R = re; print(R.findall(r"(\w)(\d)", "a1 b2"), R.search(r"b+", "aabbb").group(), R.match("x", "y"), R.split(r"(-)", "a-b"), R.sub(r"(?P<n>\d)", r"<\g<n>>", "a1"), R.compile(r"a.c", R.S | R.I).search("A\nC").start(), [m.start() for m in R.finditer("a", "banana")], R.escape("a.b*c"), R.sub(r"\s+", " ", " a  b "), R.fullmatch(r"\w+", "ab c"), R.subn("a", "b", "aa"), R.search(r"(a)|(b)", "b").groups(), R.search(r"(a)|(b)", "b").lastindex, R.match(r"(?i:A)b", "ab") is not None, R.findall(r"(?m)^\w", "a\nb"), R.search(r"(?<=\$)\d+", "a$45")[0], R.split(r"x*", "axbc"), R.sub("x*", "-", "abxd"), R.compile("a(b)?").match("a").group(1), repr(R.match("a", "ab")), repr(R.compile("a", R.I)))
H = heapq; h = [5, 1, 4]; H.heapify(h); H.heappush(h, 0); print(H.heappop(h), h, H.nlargest(2, h), H.nsmallest(1, h, key=lambda x: -x), H.heappushpop(h, 2), H.heapreplace(h, 9), list(H.merge([1, 3], [2]))); a = [[1], 2]; b = copy.deepcopy(a); b[0].append(3); cc = copy.copy(a); cc[0].append(9); print(a, b, cc)
@contextlib.contextmanager
def cm(x):
    print("enter"); 
    try: yield x * 2
    except ValueError as e: print("caught", e)
    finally: print("exit")
with cm(4) as v: print(v); raise ValueError("inside")
with contextlib.suppress(KeyError): {}["x"]
with contextlib.nullcontext(3) as z: print(z)
Q = enum.Enum("Q", "A B"); print(Q.A, Q["B"].value, Q(1), len(Q), list(Q), Q.A == 1, S(Q, 9), S(lambda: Q["Z"]), Q.A in Q, hash(Q.A) == hash(Q.A), Q.A.name)
class Co(enum.Enum):
    RED = (1, "r"); BLUE = (2, "b")
    def __init__(self, n, s): self.n, self.s = n, s
    @property
    def up(self): return self.s.upper()
    @classmethod
    def by(cls, s): return next(c for c in cls if c.s == s)
print(Co.RED.n, Co.BLUE.up, Co.by("b"), Co.RED.value, repr(Co.RED), Co((1, "r")) is Co.RED)
class Lv(enum.IntEnum): LOW = 1; HIGH = 5
print(Lv.HIGH > Lv.LOW, Lv.LOW + 1, f"{Lv.LOW}", str(Lv.HIGH), sorted([Lv.HIGH, Lv.LOW]), Lv(5).name, max(Lv), {Lv.LOW: 1}[1], json.dumps({"l": Lv.HIGH}), "%d" % Lv.HIGH)
print(statistics.mode([1, 1, 2]), statistics.pstdev([1, 2, 3]), S(statistics.mean, []), statistics.fmean([1, 2]), statistics.quantiles([1, 2, 3, 4], n=4), textwrap.fill("aaa bbb ccc", 7), textwrap.indent("a\nb", "> "), textwrap.wrap("aaa bbb ccc", 7))
