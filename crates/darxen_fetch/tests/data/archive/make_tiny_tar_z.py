"""Writes a small GCP-style .tar.Z: Unix compress format, 9-bit codes only."""
import io, sys, tarfile

def compress_z(data: bytes) -> bytes:
    # Block mode, 9-bit codes throughout: a CLEAR (256) before the table
    # reaches 512 entries (where a decoder would widen the codes), padded to
    # the 9-byte code group as `compress` does after a CLEAR.
    out, acc, nacc, bits = bytearray(b"\x1f\x9d\x90"), 0, 0, 0
    def emit(code, width=9):
        nonlocal acc, nacc, bits
        acc |= code << nacc; nacc += width; bits += width
        while nacc >= 8:
            out.append(acc & 0xFF); acc >>= 8; nacc -= 8
    def fresh():
        return {bytes([i]): i for i in range(256)}, 257
    table, free = fresh()
    w = b""
    for b in data:
        wc = w + bytes([b])
        if wc in table:
            w = wc
            continue
        emit(table[w])
        table[wc] = free; free += 1
        if free == 511:
            emit(256)
            pad = (-bits) % 72
            while pad:
                n = min(pad, 16); emit(0, n); pad -= n
            table, free = fresh()
        w = bytes([b])
    if w:
        emit(table[w])
    if nacc:
        out.append(acc & 0xFF)
    return bytes(out)

buf = io.BytesIO()
with tarfile.open(fileobj=buf, mode="w", format=tarfile.USTAR_FORMAT) as tar:
    for name in ["KOUN_SDUS54_N0QTLX_201305201945", "KOUN_SDUS54_N0QTLX_201305202010",
                 "KOUN_SDUS84_N0UTLX_201305202015", "KOUN_NXUS64_GSMTLX_201305202000",
                 "KOUN_SDUS54_N0QTLX_201305202100", "KOUN_SDUS54_N0QTLX_201305202040"]:
        body = ("member " + name + "\n").encode()
        info = tarfile.TarInfo(name); info.size = len(body); info.mtime = 1369080000
        tar.addfile(info, io.BytesIO(body))
open(sys.argv[1], "wb").write(compress_z(buf.getvalue()))
