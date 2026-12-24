class Assembly:
    def __init__(self):
        self.parts = {}
        self.places = {}
        self.mates = []

    def add(self, name, shape, color=None):
        if name in self.parts:
            raise ValueError(f"the assembly already has a part named {name}")
        if not shape.solids():
            raise ValueError(f"{name} has no solid")
        shape.label = name
        if color is not None:
            shape.color = Color(color) if isinstance(color, str) else color
        self.parts[name] = shape
        self.places[name] = shape

    def index(self, name, face):
        if name not in self.parts:
            raise ValueError(f"the assembly has no part named {name}")
        face = face.face() if isinstance(face, ShapeList) else face
        for at, known in enumerate(self.parts[name].faces()):
            if known.is_same(face):
                return at
        raise ValueError(f"the face of this mate is not a face of {name}")

    def frame(self, name, at):
        face = self.places[name].faces()[at]
        if face.geom_type == GeomType.PLANE:
            return face.center(), face.normal_at()
        if face.geom_type == GeomType.CYLINDER:
            axis = face.axis_of_rotation
            return axis.position, axis.direction
        raise ValueError(f"a mate of {name} needs a flat or a round face")

    def turn(self, name, start, end):
        axis = start.cross(end)
        if axis.length < 1e-9:
            if start.dot(end) > 0:
                return
            axis = start.cross(Vector(1, 0, 0))
            if axis.length < 1e-6:
                axis = start.cross(Vector(0, 1, 0))
        angle = math.degrees(math.atan2(start.cross(end).length, start.dot(end)))
        self.places[name] = self.places[name].rotate(Axis((0, 0, 0), axis), angle)

    def face_to_face(self, name, face, other, other_face, gap=0.0):
        self.mate("face to face", name, face, other, other_face, gap)

    def coaxial(self, name, face, other, other_face):
        self.mate("coaxial", name, face, other, other_face, 0.0)

    def fixed(self, name, other):
        for part in (name, other):
            if part not in self.parts:
                raise ValueError(f"the assembly has no part named {part}")
        self.mates.append(("fixed", name, None, other, None, 0.0))

    def mate(self, kind, name, face, other, other_face, gap):
        if name == other:
            raise ValueError(f"{name} cannot have a mate with itself")
        mate = (kind, name, self.index(name, face), other, self.index(other, other_face), gap)
        flat = self.parts[name].faces()[mate[2]].geom_type == GeomType.PLANE
        if (kind == "face to face") != flat:
            raise ValueError(f"a {kind} mate of {name} needs a {'round' if flat else 'flat'} face")
        if any(earlier[0] == "fixed" and earlier[1] == name for earlier in self.mates):
            raise ValueError(f"{name} is fixed and cannot move for another mate")
        _, direction = self.frame(name, mate[2])
        _, target = self.frame(other, mate[4])
        opposite = kind == "face to face" or direction.dot(target) < 0
        self.turn(name, direction, target * -1 if opposite else target)
        self.mates.append(mate)
        for _ in range(20):
            for known in self.mates:
                if known[1] == name:
                    self.places[name] = Pos(*self.miss(known)) * self.places[name]

    def miss(self, mate):
        kind, name, at, other, other_at, gap = mate
        start, _ = self.frame(name, at)
        end, normal = self.frame(other, other_at)
        away = end - start
        along = normal * away.dot(normal)
        return along + normal * gap if kind == "face to face" else away - along

    def compound(self):
        for mate in self.mates:
            if mate[0] == "fixed":
                continue
            _, direction = self.frame(mate[1], mate[2])
            _, target = self.frame(mate[3], mate[4])
            if self.miss(mate).length > 1e-4 or direction.cross(target).length > 1e-6:
                raise ValueError(
                    f"the {mate[0]} mate between {mate[1]} and {mate[3]} does not hold. "
                    "The mates of this part contradict each other"
                )
        loose = [name for name in self.parts if name not in {mate[1] for mate in self.mates}]
        if len(loose) > 1:
            raise ValueError(
                f"only the first part may stand without a mate, and {', '.join(loose)} have none"
            )
        placed = list(self.places.items())
        for at, (name, shape) in enumerate(placed):
            for other, second in placed[at + 1 :]:
                shared = shape & second
                volume = shared.volume if shared else 0
                if volume > 0.01:
                    raise ValueError(f"{name} and {other} overlap by {volume:.2f} mm3")
        for name, shape in placed:
            shape.label = name
        return Compound(label="assembly", children=[shape for _, shape in placed])
