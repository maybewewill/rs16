tags = {"vip": "[VIP] ", "admin": "[ADMIN] "}; who = [("al", {"vip"}), ("bo", set()), ("cy", {"admin", "vip"})]
print([next((tags[t] for t in ("admin", "vip") if t in s), "") + n for n, s in who], sum("vip" in s for _, s in who), {t: [n for n, s in who if t in s] for t in tags}, sorted(set().union(*(s for _, s in who))))
