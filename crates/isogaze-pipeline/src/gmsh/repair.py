import heapq
import time
from math import acos, degrees, sqrt

import numpy as np

LONGEST_RING = 7
LEAST_GAIN = 1e-3
ENOUGH = 1.05
RETRIES = 3
LEAST_VISITS = 200
VISITS_PER_CELL = 4
MOST_FORCED = 60
WORSE_FOR_NOW = 0.4
NORMAL_AGREEMENT = 0.2
SAME_VOLUME = 1e-6
SPACE_DIRECTIONS = [tuple(way) for way in directions_in_space().tolist()]
NODE_STEPS = (0.4, 0.15, 0.05)
SETTLING_STEPS = (0.5, 0.25, 0.1)
SETTLING_ROUNDS = 4


def minus(a, b):
    return a[0] - b[0], a[1] - b[1], a[2] - b[2]


def cross(a, b):
    return a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]


def dot(a, b):
    return a[0] * b[0] + a[1] * b[1] + a[2] * b[2]


def six_volumes(a, b, c, d):
    return dot(cross(minus(b, a), minus(c, a)), minus(d, a))


def shape_and_lengths(a, b, c, d):
    ab, ac, ad, bc, bd = minus(b, a), minus(c, a), minus(d, a), minus(c, b), minus(d, b)
    first = cross(ab, ac)
    determinant = dot(first, ad)
    if determinant <= 0:
        return None
    cd = minus(d, c)
    lab, lac, lad, lbc, lbd, lcd = (dot(edge, edge) for edge in (ab, ac, ad, bc, bd, cd))
    largest = max(lab * lac * lad, lab * lbc * lbd, lac * lbc * lcd, lad * lbd * lcd)
    if not min(lab, lac, lad, lbc, lbd, lcd) or not largest:
        return None
    return determinant, determinant / sqrt(largest), (ab, ac, ad, bc, bd, cd), (lab, lac, lad, lbc, lbd, lcd), first


def solid_score(corners, limits):
    edges, lengths = edges_of(corners)
    determinant = np.einsum("...i,...i->...", np.cross(edges[..., 0, :], edges[..., 1, :]), edges[..., 2, :])
    largest = lengths[..., CORNERS].prod(axis=-1).max(axis=-1)
    area = sum(
        np.linalg.norm(np.cross(edges[..., first, :], edges[..., second, :]), axis=-1)
        for first, second in ((0, 1), (0, 2), (1, 2), (3, 4))
    )
    longest = np.maximum(lengths.max(axis=-1), 1e-300)
    aspect = 2 * np.sqrt(6) * determinant / np.maximum(longest * area, 1e-300)
    return np.minimum(
        determinant / np.maximum(largest, 1e-300) / limits[0],
        np.minimum(aspect, lengths.min(axis=-1) / longest) * limits[1],
    )


def within_solid_limits(limits):
    least, most = limits

    def measure(a, b, c, d):
        found = shape_and_lengths(a, b, c, d)
        if found is None:
            return 0.0
        determinant, shape, (ab, ac, ad, bc, bd, _), squares, first = found
        others = (cross(ab, ad), cross(ac, ad), cross(bc, bd))
        area = sqrt(dot(first, first)) + sum(sqrt(dot(normal, normal)) for normal in others)
        longest = sqrt(max(squares))
        aspect = 2 * 6**0.5 * determinant / (longest * area)
        return min(shape / least, aspect * most, sqrt(min(squares)) / longest * most)

    return measure


def within_solver_limits(limits):
    least, most = limits

    def measure(a, b, c, d):
        found = shape_and_lengths(a, b, c, d)
        if found is None:
            return 0.0
        _, shape, edges, squares, _ = found
        lengths = [sqrt(square) for square in squares]
        cosines = [
            turn * dot(edges[i], edges[j]) / (lengths[i] * lengths[j])
            for (i, j), turn in zip(ANGLES.tolist(), TURNS.tolist())
        ]
        widest = degrees(acos(max(-1.0, min(cosines))))
        narrowest = degrees(acos(min(1.0, max(cosines))))
        worst = max((widest - 60) / 120, (60 - narrowest) / 60, 0)
        return min(shape * 2**0.5 / least, (1 - worst) / (1 - most))

    return measure


def distance_to_triangle(point, a, b, c):
    normal = cross(minus(b, a), minus(c, a))
    square = dot(normal, normal)
    offset = dot(minus(point, a), normal)
    nearest, inside = float("inf"), square > 0
    for p, q in ((a, b), (b, c), (c, a)):
        along, away = minus(q, p), minus(point, p)
        inside = inside and dot(cross(along, away), normal) >= 0
        length = dot(along, along)
        share = min(1.0, max(0.0, dot(away, along) / length)) if length else 0.0
        gap = [away[axis] - share * along[axis] for axis in range(3)]
        nearest = min(nearest, sqrt(dot(gap, gap)))
    return abs(offset) / sqrt(square) if inside else nearest


def unit(vector):
    length = sqrt(dot(vector, vector)) or 1.0
    return tuple(x / length for x in vector)


def rows_with(members, count):
    order = np.argsort(members, kind="stable")
    return np.searchsorted(members[order], np.arange(count + 1)), order


class Rows:
    def __init__(self, table):
        self.table = table
        self.count = len(table)
        self.known = {}

    def __len__(self):
        return self.count

    def __getitem__(self, index):
        if index not in self.known:
            self.known[index] = tuple(self.table[index].tolist())
        return self.known[index]

    def __setitem__(self, index, row):
        self.known[index] = row

    def append(self, row):
        self.known[self.count] = row
        self.count += 1

    def pop(self):
        self.count -= 1
        return self.known.pop(self.count)

    def result(self):
        extra = np.zeros((self.count - len(self.table), self.table.shape[1]), dtype=self.table.dtype)
        table = np.concatenate([self.table, extra])
        kept = np.ones(self.count, dtype=bool)
        for index, row in self.known.items():
            if row is None:
                kept[index] = False
            else:
                table[index] = row
        return table[kept]


class Sides:
    def __init__(self, faces, labels, count):
        self.faces = faces
        self.labels = labels
        self.first, self.order = rows_with(faces.ravel(), count)
        self.waiting = np.ones(len(faces), dtype=bool)
        self.visited = set()
        self.known = {}
        self.keys_at = {}

    def beside(self, node):
        if node not in self.visited:
            self.visited.add(node)
            if node + 1 < len(self.first):
                for index in (self.order[self.first[node] : self.first[node + 1]] // 3).tolist():
                    if self.waiting[index]:
                        self.waiting[index] = False
                        self.add(tuple(self.faces[index].tolist()), int(self.labels[index]))
        return self.keys_at.setdefault(node, set())

    def add(self, face, label):
        key = tuple(sorted(face))
        self.known[key] = (face, label)
        for node in key:
            self.keys_at.setdefault(node, set()).add(key)

    def remove(self, key):
        del self.known[key]
        for node in key:
            self.keys_at[node].discard(key)

    def __contains__(self, key):
        self.beside(key[0])
        return key in self.known

    def __getitem__(self, key):
        return self.known[key]

    def result(self):
        known = list(self.known.values())
        faces = np.array([face for face, _ in known], dtype=int).reshape(-1, 3)
        labels = np.array([label for _, label in known], dtype=int)
        return np.concatenate([self.faces[self.waiting], faces]), np.concatenate([self.labels[self.waiting], labels])


class Repair:
    def __init__(self, points, cells, faces, labels, measure, goal, reach, locked=()):
        self.points = Rows(points)
        self.measure = measure
        self.goal = goal
        self.reach = reach
        self.locked = set(locked)
        self.cells = Rows(cells)
        self.quality = {}
        self.first, self.order = rows_with(cells.ravel(), len(points))
        self.stars = {}
        self.sides = Sides(faces, labels, len(points))
        self.seen = {}
        self.shifted = set()
        self.moved = 0.0
        self.changes = 0

    def star(self, node):
        found = self.stars.get(node)
        if found is None:
            known = node + 1 < len(self.first)
            found = set((self.order[self.first[node] : self.first[node + 1]] // 4).tolist()) if known else set()
            self.stars[node] = found
        return found

    def around(self, a, b):
        return self.star(a) & self.star(b)

    def value(self, cell):
        found = self.quality.get(cell)
        if found is None:
            found = self.quality[cell] = self.measured(self.cells[cell])
        return found

    def measured(self, nodes):
        a, b, c, d = nodes
        p = self.points
        return self.measure(p[a], p[b], p[c], p[d])

    def volume(self, nodes):
        a, b, c, d = nodes
        p = self.points
        return six_volumes(p[a], p[b], p[c], p[d])

    def normal(self, face):
        a, b, c = (self.points[node] for node in face)
        normal = cross(minus(b, a), minus(c, a))
        return unit(normal)

    def away(self, point, face):
        return distance_to_triangle(point, *(self.points[node] for node in face))

    def departure(self, fresh, old_sides, new_sides):
        largest = 0.0
        for point in [*fresh, *(point for key in old_sides for point in self.seen.get(key, ()))]:
            largest = max(largest, min(self.away(point, face) for face, _ in new_sides))
            if largest > self.reach:
                return None
        return largest

    def middle(self, a, b):
        return tuple((x + y) / 2 for x, y in zip(self.points[a], self.points[b]))

    def on_faces(self, sides, old_sides):
        old = [self.sides[key] for key in old_sides]
        if len({label for _, label in old}) == 1:
            return sides
        found = []
        for face, label in sides:
            centre = tuple(sum(axis) / 3 for axis in zip(*(self.points[node] for node in face)))
            near = {}
            for before, name in old:
                near[name] = min(near.get(name, float("inf")), self.away(centre, before))
            closest = min(near, key=near.get)
            found.append((face, label if near[label] <= near[closest] + LEAST_GAIN * self.reach else closest))
        return found

    def replace(self, old, new, old_sides, new_sides, fresh):
        for cell in old:
            for node in self.cells[cell]:
                self.star(node).discard(cell)
            self.cells[cell] = None
            self.quality.pop(cell, None)
        for cell in new:
            index = len(self.cells)
            for node in cell:
                self.star(node).add(index)
            self.cells.append(cell)
        points = [*fresh, *(point for key in old_sides for point in self.seen.pop(key, ()))]
        for key in old_sides:
            self.sides.remove(key)
        for face, label in new_sides:
            self.sides.add(face, label)
        for point in points:
            nearest = min((face for face, _ in new_sides), key=lambda face: self.away(point, face))
            self.seen.setdefault(tuple(sorted(nearest)), []).append(point)
        self.changes += 1

    def collapse(self, gone, kept):
        if gone in self.locked:
            return None
        old_sides = self.sides.beside(gone)
        stay, crossed = [], []
        for key in old_sides:
            (crossed if kept in key else stay).append(key)
        if old_sides and (len(crossed) != 2 or not stay):
            return None
        shared = self.around(gone, kept)
        changed = self.star(gone) - shared
        if not changed:
            return None
        worst = min(map(self.value, self.star(gone)))
        least = float("inf")
        new = []
        for cell in changed:
            nodes = tuple(kept if node == gone else node for node in self.cells[cell])
            least = min(least, self.measured(nodes))
            if least <= worst + LEAST_GAIN:
                return None
            new.append(nodes)
        opposite = {node for cell in shared for node in self.cells[cell]}
        beside_gone = {node for cell in self.star(gone) for node in self.cells[cell]}
        beside_kept = {node for cell in self.star(kept) for node in self.cells[cell]}
        if (beside_gone & beside_kept) != opposite:
            return None
        new_sides, moved, fresh = [], 0.0, ()
        if old_sides:
            rim = {node for key in old_sides for node in key}
            other = {node for key in self.sides.beside(kept) for node in key}
            if rim & other != {node for key in crossed for node in key}:
                return None
            for key in stay:
                before, label = self.sides[key]
                after = tuple(kept if node == gone else node for node in before)
                if tuple(sorted(after)) in self.sides:
                    return None
                if dot(self.normal(before), self.normal(after)) < NORMAL_AGREEMENT:
                    return None
                new_sides.append((after, label))
            new_sides = self.on_faces(new_sides, old_sides)
            fresh = [self.middle(gone, node) for node in rim - {gone}]
            if gone not in self.shifted:
                fresh.append(self.points[gone])
            moved = self.departure(fresh, old_sides, new_sides)
            if moved is None:
                return None
        old = [*shared, *changed]
        return min(least, self.goal) - worst, moved, old, new, list(old_sides), new_sides, None, fresh

    def ring(self, a, b, shared):
        beside = {}
        for cell in shared:
            first, second = (node for node in self.cells[cell] if node != a and node != b)
            beside.setdefault(first, []).append(second)
            beside.setdefault(second, []).append(first)
        ends = [node for node, others in beside.items() if len(others) == 1]
        if len(ends) not in (0, 2):
            return None
        chain = [ends[0] if ends else next(iter(beside))]
        previous = None
        while True:
            onward = [node for node in beside[chain[-1]] if node != previous]
            if not onward or onward[0] == chain[0]:
                break
            previous = chain[-1]
            chain.append(onward[0])
        return (chain, bool(ends)) if len(chain) == len(beside) else None

    def new_faces(self, a, b, head, tail, shared):
        old_sides = [tuple(sorted((a, b, head))), tuple(sorted((a, b, tail)))]
        if any(key not in self.sides for key in old_sides) or self.around(head, tail) - shared:
            return None
        if any(self.locked.issuperset(key) for key in old_sides):
            return None
        before = [self.normal(self.sides[key][0]) for key in old_sides]
        faces = [(a, head, tail), (b, tail, head)]
        if dot(self.normal(faces[0]), before[0]) < 0:
            faces = [face[::-1] for face in faces]
        after = [self.normal(face) for face in faces]
        if min(dot(old, new) for old in before for new in after) < NORMAL_AGREEMENT:
            return None
        if any(tuple(sorted(face)) in self.sides for face in faces):
            return None
        middle = self.middle(a, b)
        new_sides = self.on_faces([(face, self.sides[key][1]) for face, key in zip(faces, old_sides)], old_sides)
        moved = self.departure((middle,), old_sides, new_sides)
        return None if moved is None else (moved, old_sides, new_sides, (middle,))

    def remove_edge(self, a, b):
        shared = self.around(a, b)
        if not 0 < len(shared) <= LONGEST_RING:
            return None
        found = self.ring(a, b, shared)
        if found is None:
            return None
        chain, is_open = found
        count = len(chain)
        moved, old_sides, new_sides, fresh = 0.0, [], [], ()
        if is_open:
            surface = self.new_faces(a, b, chain[0], chain[-1], shared)
            if surface is None:
                return None
            moved, old_sides, new_sides, fresh = surface
        elif count < 3:
            return None
        worst = min(map(self.value, shared))
        if sum(self.volume((a, x, y, b)) for x, y in zip(chain, chain[1:])) < 0:
            chain.reverse()
        needed = worst + LEAST_GAIN
        pieces = {}

        def pair(i, j, k):
            found = pieces.get((i, j, k))
            if found is None:
                value = self.measured((a, chain[i], chain[j], chain[k]))
                if value > needed:
                    value = min(value, self.measured((b, chain[k], chain[j], chain[i])))
                found = pieces[i, j, k] = value
            return found

        best = {(i, i + 1): (float("inf"), ()) for i in range(count - 1)}
        for span in range(2, count):
            for i in range(count - span):
                k = i + span
                options = []
                for j in range(i + 1, k):
                    value = min(best[i, j][0], best[j, k][0])
                    if value > needed:
                        value = min(value, pair(i, j, k))
                    options.append((value, best[i, j][1] + best[j, k][1] + ((i, j, k),)))
                best[i, k] = max(options, key=lambda option: option[0])
        value, chosen = best[0, count - 1]
        if value <= needed:
            return None
        new = []
        for i, j, k in chosen:
            new.append((a, chain[i], chain[j], chain[k]))
            new.append((b, chain[k], chain[j], chain[i]))
        if not is_open:
            before = sum(self.volume(self.cells[cell]) for cell in shared)
            if abs(sum(map(self.volume, new)) - before) > SAME_VOLUME * abs(before):
                return None
        for i, j, k in chosen:
            for x, y in ((i, j), (j, k), (i, k)):
                if y - x > 1 and not (x == 0 and y == count - 1) and self.around(chain[x], chain[y]) - shared:
                    return None
        return min(value, self.goal) - worst, moved, list(shared), new, old_sides, new_sides, None, fresh

    def flip_face(self, cell, apex):
        face = [node for node in self.cells[cell] if node != apex]
        others = (self.star(face[0]) & self.star(face[1]) & self.star(face[2])) - {cell}
        if len(others) != 1:
            return None
        other = others.pop()
        far = next(node for node in self.cells[other] if node not in face)
        if self.around(apex, far):
            return None
        worst = min(self.value(cell), self.value(other))
        new, least = [], float("inf")
        for i in range(3):
            nodes = (apex, far, face[i], face[(i + 1) % 3])
            if self.volume(nodes) < 0:
                nodes = (far, apex, *nodes[2:])
            least = min(least, self.measured(nodes))
            if least <= worst + LEAST_GAIN:
                return None
            new.append(nodes)
        before = self.volume(self.cells[cell]) + self.volume(self.cells[other])
        if abs(sum(map(self.volume, new)) - before) > SAME_VOLUME * abs(before):
            return None
        return min(least, self.goal) - worst, 0.0, [cell, other], new, (), (), None, ()

    def directions(self, node):
        sides = self.sides.beside(node)
        if not sides:
            return SPACE_DIRECTIONS
        meeting = {}
        for key in sides:
            for other in key:
                if other != node:
                    meeting.setdefault(other, set()).add(self.sides[key][1])
        crease = [other for other, labels in meeting.items() if len(labels) > 1]
        if crease:
            ways = [minus(self.points[other], self.points[node]) for other in crease]
            return [unit(way) for way in ways] if len(crease) == 2 else []
        normals = [self.normal(self.sides[key][0]) for key in sides]
        upright = unit(tuple(map(sum, zip(*normals))))
        flat = []
        for direction in SPACE_DIRECTIONS:
            height = dot(direction, upright)
            along = tuple(x - height * n for x, n in zip(direction, upright))
            length = sqrt(dot(along, along))
            if length > 0.1:
                flat.append(tuple(x / length for x in along))
        return flat

    def move(self, node):
        if node in self.locked:
            return None
        directions = self.directions(node)
        if not directions:
            return None
        around = list(self.star(node))
        nodes = sorted(around, key=self.value)
        here = self.points[node]
        worst = self.value(nodes[0])
        near = {other for cell in around for other in self.cells[cell]} - {node}
        gaps = [minus(self.points[other], here) for other in near]
        nearest = sqrt(min(dot(gap, gap) for gap in gaps))
        sides = list(self.sides.beside(node))
        before = [self.normal(self.sides[key][0]) for key in sides]
        best, place, moved = worst + LEAST_GAIN, None, 0.0
        for step in NODE_STEPS:
            for direction in directions:
                there = tuple(x + step * nearest * way for x, way in zip(here, direction))
                self.points[node] = there
                least = float("inf")
                for cell in nodes:
                    least = min(least, self.measured(self.cells[cell]))
                    if least <= best:
                        break
                else:
                    away = self.slid(here, sides, before)
                    if away is not None:
                        best, place, moved = least, there, away
        self.points[node] = here
        if place is None:
            return None
        cells = [self.cells[cell] for cell in around]
        kept = [self.sides[key] for key in sides]
        fresh = (here,) if sides and node not in self.shifted else ()
        return min(best, self.goal) - worst, moved, around, cells, sides, kept, (node, place), fresh

    def slid(self, here, sides, before):
        if not sides:
            return 0.0
        faces = [self.sides[key] for key in sides]
        if any(dot(old, self.normal(face)) < NORMAL_AGREEMENT for old, (face, _) in zip(before, faces)):
            return None
        return self.departure((here,), sides, faces)

    def split(self, a, b, settled=False, forced=False):
        shared = self.around(a, b)
        sides = [key for key in self.sides.beside(a) if b in key]
        if any(self.locked.issuperset(key) for key in sides):
            return None
        needed = min(map(self.value, shared)) + LEAST_GAIN
        middle = len(self.points)
        new = [
            tuple(middle if node == end else node for node in self.cells[cell])
            for cell in shared
            for end in (a, b)
        ]
        p, q = self.points[a], self.points[b]
        place = tuple((x + y) / 2 for x, y in zip(p, q))
        self.points.append(place)
        least = min(map(self.measured, new))
        if settled:
            along = minus(q, p)
            length = sqrt(dot(along, along))
            tangent = tuple(x / length for x in along)
            ways = [tangent, tuple(-x for x in tangent)] if sides else SPACE_DIRECTIONS
            place, least = self.settle(middle, new, ways, length / 2, least)
        self.points.pop()
        if least <= (WORSE_FOR_NOW * needed if forced else needed):
            return None
        new_sides = [
            (tuple(middle if node == end else node for node in self.sides[key][0]), self.sides[key][1])
            for key in sides
            for end in (a, b)
        ]
        gain = min(least, self.goal) - needed + LEAST_GAIN
        return gain, 0.0, list(shared), new, sides, new_sides, (middle, place), ()

    def settle(self, node, cells, ways, reach, least):
        place = self.points[node]
        for step in SETTLING_STEPS:
            for _ in range(SETTLING_ROUNDS):
                before = least
                for way in ways:
                    there = tuple(x + step * reach * w for x, w in zip(place, way))
                    self.points[node] = there
                    worst = float("inf")
                    for cell in cells:
                        worst = min(worst, self.measured(cell))
                        if worst <= least:
                            break
                    else:
                        best, least = there, worst
                if least == before:
                    break
                place = best
        self.points[node] = place
        return place, least

    def options(self, cell):
        nodes = self.cells[cell]
        for i in range(4):
            for j in range(4):
                if i != j:
                    yield self.collapse(nodes[i], nodes[j])
        for i in range(4):
            for j in range(i + 1, 4):
                yield self.remove_edge(nodes[i], nodes[j])
        for node in nodes:
            yield self.flip_face(cell, node)

    def more_options(self, cell):
        nodes = self.cells[cell]
        for i in range(4):
            for j in range(i + 1, 4):
                yield self.split(nodes[i], nodes[j])
        for node in nodes:
            yield self.move(node)

    def last_options(self, cell):
        nodes = self.cells[cell]
        for i in range(4):
            for j in range(i + 1, 4):
                yield self.split(nodes[i], nodes[j], settled=True)

    def split_longest(self, cell):
        nodes = self.cells[cell]
        edges = [(nodes[i], nodes[j]) for i in range(4) for j in range(i + 1, 4)]

        def length(edge):
            way = minus(self.points[edge[0]], self.points[edge[1]])
            return dot(way, way)

        return self.split(*max(edges, key=length), forced=True)

    def run(self, poor):
        waiting = [(self.value(cell), cell) for cell in poor if self.value(cell) < ENOUGH]
        heapq.heapify(waiting)
        queued = {cell for _, cell in waiting}
        tries = {}
        visits = LEAST_VISITS + VISITS_PER_CELL * len(waiting)
        forced = MOST_FORCED
        while waiting and visits:
            visits -= 1
            _, cell = heapq.heappop(waiting)
            queued.discard(cell)
            if self.cells[cell] is None:
                continue
            found = [option for option in self.options(cell) if option is not None]
            if all(self.value(cell) + option[0] < ENOUGH for option in found):
                found += [option for option in self.more_options(cell) if option is not None]
            if not found and self.value(cell) < 1:
                found = [option for option in self.last_options(cell) if option is not None]
            if not found:
                if self.value(cell) < 1 and tries.get(cell, 0) < RETRIES:
                    tries[cell] = tries.get(cell, 0) + 1
                    around = {near for node in self.cells[cell] for near in self.star(node)} - queued
                    for near in around - {cell}:
                        if self.value(near) < self.goal:
                            queued.add(near)
                            heapq.heappush(waiting, (self.value(near), near))
                    queued.add(cell)
                    heapq.heappush(waiting, (self.goal, cell))
                    continue
                split = self.split_longest(cell) if self.value(cell) < 1 and forced else None
                if split is None:
                    continue
                forced -= 1
                found = [split]
            _, moved, old, new, old_sides, new_sides, place, fresh = max(
                found, key=lambda option: (option[0], -option[1])
            )
            self.moved = max(self.moved, moved)
            if place is not None:
                self.shifted.add(place[0])
                if place[0] == len(self.points):
                    self.points.append(place[1])
                else:
                    self.points[place[0]] = place[1]
            self.replace(old, new, old_sides, new_sides, fresh)
            for near in {cell for item in new for node in item for cell in self.star(node)}:
                if near not in queued and self.value(near) < ENOUGH:
                    queued.add(near)
                    heapq.heappush(waiting, (self.value(near), near))
        return self

    def result(self):
        return self.points.result(), self.cells.result(), *self.sides.result()


def edge_keys(cells, count):
    ends = np.sort(cells[:, np.array(TETRAHEDRON_EDGES)], axis=-1)
    return ends[..., 0] * count + ends[..., 1]


def with_middles(points, before, cells, faces, labels, place, moved=()):
    count = len(points)
    has_moved = np.zeros(count, dtype=bool)
    has_moved[moved] = True
    known, at = np.unique(edge_keys(before, count), return_index=True)
    middles = before[:, 4:].ravel()[at]
    keys, owner = np.unique(edge_keys(cells, count), return_inverse=True)
    is_known = np.isin(keys, known) & ~has_moved[keys // count] & ~has_moved[keys % count]
    nodes = np.zeros(len(keys), dtype=int)
    nodes[is_known] = middles[np.searchsorted(known, keys[is_known])]
    fresh = keys[~is_known]
    ends = np.stack([fresh // count, fresh % count], axis=1)
    places = points[ends].mean(axis=1)
    surface = np.sort(faces[:, [[0, 1], [1, 2], [2, 0]]], axis=-1)
    outer, first = np.unique(surface[..., 0] * count + surface[..., 1], return_index=True)
    for label in np.unique(labels) if place else ():
        chosen = np.flatnonzero(np.isin(fresh, outer[labels[first // 3] == label]))
        if not len(chosen):
            continue
        moved = place(label, places[chosen])
        near = np.linalg.norm(moved - places[chosen], axis=1) <= MIDDLE_REACH * np.linalg.norm(
            points[ends[chosen, 0]] - points[ends[chosen, 1]], axis=1
        )
        places[chosen[near]] = moved[near]
    nodes[~is_known] = count + np.arange(len(fresh))
    return np.concatenate([points, places]), np.concatenate([cells, nodes[owner.reshape(-1, 6)]], axis=1)


def with_face_middles(count, cells, faces):
    keys, first = np.unique(edge_keys(cells, count), return_index=True)
    middles = cells[:, 4:].ravel()[first]
    ends = np.sort(faces[:, [[0, 1], [1, 2], [2, 0]]], axis=-1)
    return np.concatenate([faces, middles[np.searchsorted(keys, ends[..., 0] * count + ends[..., 1])]], axis=1)


def write_rows(file, form, table):
    file.write(form * len(table) % tuple(table.ravel().tolist()))


def write_mesh(path, points, cells, parts, faces, regions):
    used, members = np.unique(np.concatenate([cells.ravel(), faces.ravel()]), return_inverse=True)
    members += 1
    split = cells.size
    with open(path, "w", encoding="ascii") as file:
        file.write(f"$MeshFormat\n2.2 0 8\n$EndMeshFormat\n$Nodes\n{len(used)}\n")
        numbers = np.arange(1, len(used) + 1)
        write_rows(file, "%d %.17g %.17g %.17g\n", np.column_stack([numbers, points[used]]))
        file.write(f"$EndNodes\n$Elements\n{len(cells) + len(faces)}\n")
        for code, rows, marks, start in (
            (9, members[split:].reshape(-1, 6), regions, 1),
            (11, members[:split].reshape(-1, 10), parts, 1 + len(faces)),
        ):
            if len(rows):
                numbers = np.arange(start, start + len(rows))
                kind = np.full(len(rows), code)
                two = np.full(len(rows), 2)
                table = np.column_stack([numbers, kind, two, marks, marks, rows])
                write_rows(file, " ".join(["%d"] * table.shape[1]) + "\n", table)
        file.write("$EndElements\n")
