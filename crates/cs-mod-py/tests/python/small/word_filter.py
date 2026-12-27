bad = {"noob", "idiot"}
def clean(t): return " ".join("*" * len(w) if w.strip(".,!?").lower() in bad else w for w in t.split(" "))
def warn(log, who): log[who] = log.get(who, 0) + 1; return ("kick" if log[who] >= 3 else "warn"), log[who]
print(clean("You noob, IDIOT! go"), clean("nice shot")); log = {}; print([warn(log, "al") for _ in range(3)], warn(log, "bo"), log)
