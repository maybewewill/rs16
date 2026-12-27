data = bytes(range(60, 85))
for i in range(0, len(data), 8): row = data[i:i + 8]; print(f"{i:04x}  {' '.join(f'{b:02x}' for b in row):<23}  {''.join(chr(b) if 32 <= b < 127 else '.' for b in row)}")
print(sum(data) & 0xFF, data.hex(" ")[:8], int.from_bytes(data[:4], "little"), bytes(reversed(data[:3])))
