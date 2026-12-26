try:
    mesh_in("/input", "/work")
except Exception as error:
    stop(1, f"gmsh: {error}")
