def apply(projected, event):
    key, version, value = event
    if key not in projected or version > projected[key][0]:
        projected[key] = version, value

view = {}
for e in [("ticket", 1, "open"), ("ticket", 3, "closed"),
          ("ticket", 3, "closed"), ("ticket", 2, "assigned")]:
    apply(view, e)
assert view == {"ticket": (3, "closed")}
print("Projected state:", view)
