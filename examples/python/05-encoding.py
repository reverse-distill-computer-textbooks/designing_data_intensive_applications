def decode(data):
    fields = {}
    while data:
        if len(data) < 2 or len(data) < 2 + data[1]:
            raise ValueError("truncated field")
        tag, size = data[:2]
        if tag == 1:
            fields[tag] = data[2:2 + size]
        data = data[2 + size:]
    return fields

assert decode(bytes([2, 1, 99, 1, 2, 65, 66])) == {1: b"AB"}
try:
    decode(bytes([1, 5, 65]))
except ValueError:
    pass
else:
    raise AssertionError("accepted truncated data")
print("Old reader decoded field 1 after skipping new field 2.")
