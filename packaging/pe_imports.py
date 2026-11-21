"""Windows 실행 파일(PE)이 직접 가져오는 DLL 이름을 출력한다(#14).

Git Bash의 `ldd`는 시스템 DLL이 끌어오는 DLL까지 따라가고 api-ms-win-* 이름을 풀지 못해 오탐하거나 실패한다.
배포 파일이 무엇에 기대는지는 실행 파일의 가져오기 표(import table)에 적힌 이름만 보면 된다. 지연 로드 가져오기
(데이터 디렉터리 13번)는 보지 않는다. Rust MSVC 기본 빌드는 지연 로드를 쓰지 않는다.

사용: python packaging/pe_imports.py <exe>
"""

import struct
import sys


def imports(data):
    pe = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe : pe + 4] != b"PE\0\0":
        raise ValueError("PE 파일이 아니다")
    sections_count = struct.unpack_from("<H", data, pe + 6)[0]
    optional_size = struct.unpack_from("<H", data, pe + 20)[0]
    optional = pe + 24
    magic = struct.unpack_from("<H", data, optional)[0]
    # 데이터 디렉터리 시작: PE32+(0x20b)는 112, PE32(0x10b)는 96. 1번이 가져오기 표다.
    directories = optional + (112 if magic == 0x20B else 96)
    import_rva = struct.unpack_from("<I", data, directories + 8)[0]
    sections = []
    table = optional + optional_size
    for i in range(sections_count):
        entry = table + 40 * i
        virtual_size, virtual_address, raw_size, raw_pointer = struct.unpack_from(
            "<IIII", data, entry + 8
        )
        sections.append((virtual_address, max(virtual_size, raw_size), raw_pointer))

    def offset(rva):
        for start, size, raw in sections:
            if start <= rva < start + size:
                return raw + rva - start
        raise ValueError(f"RVA {rva:#x}가 어느 구역에도 없다")

    names = []
    if import_rva == 0:
        return names
    descriptor = offset(import_rva)
    while True:
        fields = struct.unpack_from("<IIIII", data, descriptor)
        if not any(fields):
            break
        name_at = offset(fields[3])
        names.append(data[name_at : data.index(b"\0", name_at)].decode("ascii"))
        descriptor += 20
    return names


def main():
    with open(sys.argv[1], "rb") as handle:
        data = handle.read()
    for name in imports(data):
        print(name)


if __name__ == "__main__":
    main()
