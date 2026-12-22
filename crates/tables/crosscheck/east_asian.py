"""Writes crates/tables/data/east_asian.bin from CPython's codecs, which fontTools reads and writes
the East Asian `name` records with.

Per encoding (Shift-JIS, GB 2312, Big5, EUC-KR, Johab): the number of rows, then each row as its
lead byte (0 for the row of single bytes), its first and last trail byte and one big-endian UTF-16
unit for each trail byte between them, 0 where the encoding has no character. ASCII is the same in
all five and left out. A character with two codes is encoded as the last of them.

    python3 east_asian.py ../data/east_asian.bin
"""

import struct
import sys

out = bytearray()
for name in ["shift_jis", "gb2312", "big5", "euc_kr", "johab"]:

    def decode(data):
        try:
            text = data.decode(name)
        except UnicodeDecodeError:
            return None
        return ord(text) if len(text) == 1 else None

    assert all(bytes([i]).decode(name) == chr(i) for i in range(128))
    single = {a: decode(bytes([a])) for a in range(0x80, 0x100) if decode(bytes([a]))}
    rows = {0: single} if single else {}
    for lead in range(0x80, 0x100):
        row = {b: decode(bytes([lead, b])) for b in range(256)} if lead not in single else {}
        row = {b: u for b, u in row.items() if u}
        if row:
            rows[lead] = row
    last = {u: bytes([b]) if lead == 0 else bytes([lead, b]) for lead, row in rows.items() for b, u in row.items()}
    assert all(chr(u).encode(name) == code for u, code in last.items())
    out.append(len(rows))
    for lead, row in rows.items():
        low, high = min(row), max(row)
        out += bytes([lead, low, high])
        out += b"".join(struct.pack(">H", row.get(b, 0)) for b in range(low, high + 1))

with open(sys.argv[1], "wb") as f:
    f.write(out)
