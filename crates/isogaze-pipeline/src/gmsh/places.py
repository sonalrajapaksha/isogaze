PLACE_GROWTH = 0.3


def size_near(places):
    centres = np.array([place["at_m"] for place in places])
    reaches = np.array([place["reach_m"] for place in places])
    sizes = np.array([place["size_m"] for place in places])

    def size(dimension, tag, x, y, z, usual):
        away = centres - (x, y, z)
        distances = np.sqrt(np.einsum("ij,ij->i", away, away))
        return min(usual, (sizes + PLACE_GROWTH * np.maximum(distances - reaches, 0)).min())

    return size
