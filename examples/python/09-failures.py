class FencedResource:
    def __init__(self):
        self.token, self.value = 0, None

    def write(self, token, value):
        if token < self.token:
            return False
        self.token, self.value = token, value
        return True

resource = FencedResource()
assert resource.write(12, "new")
assert not resource.write(11, "stale")
assert resource.write(12, "same owner")
print("Last protected write:", resource.value)
