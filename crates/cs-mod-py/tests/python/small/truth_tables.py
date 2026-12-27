print([(a, b, a and b, a or b, a ^ b, not a) for a in (False, True) for b in (False, True)])
