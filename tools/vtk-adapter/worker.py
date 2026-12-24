#!/usr/bin/env python3
"""Isolated VTK compatibility worker. JSON request on stdin or --request; JSON result on stdout or --response."""
import argparse
import gzip
import json
import math
import os
import re
import stat
import sys
import tempfile
import zlib


class Unsupported(Exception):
    pass


PROCESSOR_RE = re.compile(r'^processor(\d+)$')
FOAM_CLASS_RE = re.compile(r'\bclass\s+([A-Za-z0-9_]+)\s*;')
FILE_ACCESS_RE = re.compile(
    r"(cannot|can'?t|could ?n[o']t|failed to|unable to) open|error opening|permission denied"
    r'|operation not permitted|no such file|does not exist',
    re.IGNORECASE,
)
VTK_MESSAGE_START_RE = re.compile(r'(?m)^(?=(?:Generic )?(?:Warning|ERROR): )')
MESSAGE_LIMIT = 20
MESSAGE_LENGTH_LIMIT = 500


class VtkDiagnostics:
    def __init__(self, reader):
        from vtkmodules.vtkCommonCore import vtkOutputWindow, vtkStringOutputWindow

        self.window = vtkStringOutputWindow()
        vtkOutputWindow.SetInstance(self.window)
        self.reader_warnings = []

        def note(_caller, _event, message):
            self.reader_warnings.append(message)

        note.CallDataType = 'string0'
        reader.AddObserver('WarningEvent', note)

    def warnings(self):
        raw = self.reader_warnings + VTK_MESSAGE_START_RE.split(self.window.GetOutput())
        messages = dict.fromkeys(' '.join(message.split()) for message in raw)
        messages.pop('', None)
        denied = [message for message in messages if FILE_ACCESS_RE.search(message)]
        if denied:
            raise RuntimeError(f'VTK could not read a case file: {denied[0][:MESSAGE_LENGTH_LIMIT]}')
        return [message[:MESSAGE_LENGTH_LIMIT] for message in list(messages)[:MESSAGE_LIMIT]]


def select_arrays(selection, requested):
    names = [selection.GetArrayName(i) for i in range(selection.GetNumberOfArrays())]
    if requested is not None:
        unknown = set(requested) - set(names)
        if unknown:
            raise Unsupported(f'unknown arrays: {sorted(unknown)}')
        selection.DisableAllArrays()
        for name in requested:
            selection.EnableArray(name)
    return names


def _parse_time_dir(name):
    if name in ('constant', 'system') or PROCESSOR_RE.match(name):
        return None
    try:
        value = float(name)
    except ValueError:
        return None
    return value if math.isfinite(value) else None


def _discover_openfoam_layout(source, decomposed):
    case_dir = os.path.dirname(source)
    has_system = False
    processors = []
    with os.scandir(case_dir) as entries:
        for entry in entries:
            if entry.name == 'system' and entry.is_dir():
                has_system = True
            elif decomposed and entry.is_dir():
                match = PROCESSOR_RE.match(entry.name)
                if match:
                    processors.append((int(match.group(1)), entry.name))
    if decomposed:
        if not processors:
            raise Unsupported('decomposed OpenFOAM case has no processor<N> directories')
        processors.sort(key=lambda item: item[0])
        proc_names = [name for _, name in processors]
        ref_parent = os.path.join(case_dir, proc_names[0])
    else:
        proc_names = []
        ref_parent = case_dir

    time_dirs = []
    with os.scandir(ref_parent) as entries:
        for entry in entries:
            if entry.is_dir():
                value = _parse_time_dir(entry.name)
                if value is not None:
                    time_dirs.append((value, entry.name))
    time_dirs.sort(key=lambda item: item[0])
    return case_dir, has_system, proc_names, ref_parent, time_dirs


def _scan_time_dir_fields(time_dir_path):
    """Return {field_name: entry_filename} for regular files in one OpenFOAM time directory."""
    fields = {}
    with os.scandir(time_dir_path) as entries:
        for entry in entries:
            if not entry.is_file():
                continue
            name = entry.name
            if name.startswith('.'):
                continue
            logical = name[:-3] if name.endswith('.gz') else name
            if logical not in fields or not name.endswith('.gz'):
                fields[logical] = name
    return fields


def _read_foam_header_class(path):
    """Read only the initial FoamFile header chunk to classify point vs cell fields."""
    opener = gzip.open if path.endswith('.gz') else open
    try:
        with opener(path, 'rb') as stream:
            head = stream.read(1024)
    except PermissionError:
        raise
    except (OSError, EOFError, zlib.error):
        return None
    text = head.decode('latin-1', errors='ignore')
    match = FOAM_CLASS_RE.search(text)
    return match.group(1) if match else None


def _path_mode(path):
    try:
        return os.stat(path).st_mode
    except (FileNotFoundError, NotADirectoryError):
        return 0


def _parse_openfoam_patches(boundary_path):
    patches = ['internalMesh']
    limit = 256 * 1024
    try:
        with open(boundary_path, 'rt', encoding='latin-1', errors='ignore') as stream:
            text = stream.read(limit + 1)
    except FileNotFoundError:
        try:
            with gzip.open(boundary_path + '.gz', 'rt', encoding='latin-1', errors='ignore') as stream:
                text = stream.read(limit + 1)
        except FileNotFoundError:
            return patches

    if len(text) > limit:
        raise Unsupported(f'OpenFOAM boundary exceeds the catalog read limit: {boundary_path}')
    cleaned = re.sub(r'/\*.*?\*/', '', text, flags=re.S)
    cleaned = re.sub(r'//.*', '', cleaned)
    if re.search(r'(?m)^\s*#include', cleaned):
        raise Unsupported(f'OpenFOAM boundary includes cannot be cataloged completely: {boundary_path}')
    foam_end = cleaned.find('}')
    body = cleaned[foam_end + 1:] if foam_end != -1 else cleaned
    list_start = body.find('(')
    if list_start == -1:
        return patches
    pos = list_start + 1
    depth = 0
    for match in re.finditer(r'([A-Za-z0-9_.:/-]+)\s*\{|(\{)|(\})', body[pos:]):
        if match.group(1) and depth == 0:
            patches.append('patch/' + match.group(1))
            depth += 1
        elif match.group(2):
            depth += 1
        elif match.group(3):
            depth = max(0, depth - 1)
    return patches


def _stage_openfoam_view(staging_root, case_dir, has_system, proc_names, selected_time_names, requested_fields):
    """Build a read-only symlink view containing only constant/polyMesh, selected times, and selected fields.

    VTK 9.7.2 vtkOpenFOAMReader / vtkPOpenFOAMReader opens and fread()s the full payload of
    excluded field files during UpdateTimeStep even when disabled via DisableAllCellArrays().
    Presenting only requested times and fields in a read-only view prevents excluded field I/O
    and unselected time directory scans while reusing VTK's native ASCII/binary/gzip parsers.
    """
    view_foam = os.path.join(staging_root, 'case.foam')
    with open(view_foam, 'wb'):
        pass
    if has_system:
        os.symlink(os.path.join(case_dir, 'system'), os.path.join(staging_root, 'system'))

    has_moving_mesh = False
    roots = [(os.path.join(case_dir, p), os.path.join(staging_root, p)) for p in proc_names] if proc_names else [(case_dir, staging_root)]

    for src_root, dst_root in roots:
        if dst_root != staging_root:
            os.mkdir(dst_root)
        src_const = os.path.join(src_root, 'constant')
        if stat.S_ISDIR(_path_mode(src_const)):
            os.symlink(src_const, os.path.join(dst_root, 'constant'))
        for tname in selected_time_names:
            src_time = os.path.join(src_root, tname)
            if not stat.S_ISDIR(_path_mode(src_time)):
                raise Unsupported(f'time directory {tname} missing under {src_root}')
            dst_time = os.path.join(dst_root, tname)
            os.mkdir(dst_time)
            src_polymesh = os.path.join(src_time, 'polyMesh')
            if stat.S_ISDIR(_path_mode(src_polymesh)):
                has_moving_mesh = True
                os.symlink(src_polymesh, os.path.join(dst_time, 'polyMesh'))
            src_uniform = os.path.join(src_time, 'uniform')
            if stat.S_ISDIR(_path_mode(src_uniform)):
                os.symlink(src_uniform, os.path.join(dst_time, 'uniform'))
            if requested_fields is None:
                with os.scandir(src_time) as entries:
                    for entry in entries:
                        if entry.is_file() and not entry.name.startswith('.'):
                            os.symlink(entry.path, os.path.join(dst_time, entry.name))
            else:
                for field in requested_fields:
                    plain = os.path.join(src_time, field)
                    gz = plain + '.gz'
                    if stat.S_ISREG(_path_mode(plain)):
                        os.symlink(plain, os.path.join(dst_time, field))
                    elif stat.S_ISREG(_path_mode(gz)):
                        os.symlink(gz, os.path.join(dst_time, field + '.gz'))
    return view_foam, has_moving_mesh


def _implicit_cells_to_linear(grid):
    from vtkmodules.vtkCommonCore import vtkIdList
    from vtkmodules.vtkCommonDataModel import VTK_HEXAHEDRON, VTK_PIXEL, VTK_QUAD, VTK_VOXEL, vtkUnstructuredGrid
    count = grid.GetNumberOfCells()
    if count == 0 or grid.GetCellType(0) not in (VTK_PIXEL, VTK_VOXEL):
        return grid
    out = vtkUnstructuredGrid()
    out.SetPoints(grid.GetPoints())
    out.GetPointData().ShallowCopy(grid.GetPointData())
    out.GetCellData().ShallowCopy(grid.GetCellData())
    out.Allocate(count)
    ids = vtkIdList()
    for i in range(count):
        kind = grid.GetCellType(i)
        grid.GetCellPoints(i, ids)
        if kind == VTK_VOXEL:
            indices = (0, 1, 3, 2, 4, 5, 7, 6)
            kind = VTK_HEXAHEDRON
        elif kind == VTK_PIXEL:
            indices = (0, 1, 3, 2)
            kind = VTK_QUAD
        else:
            raise Unsupported('mixed implicit and explicit image-data cells')
        out.InsertNextCell(kind, len(indices), [ids.GetId(j) for j in indices])
    return out


COMPAT_READERS = {
    'ensight': ('vtkIOEnSight', 'vtkGenericEnSightReader', 'SetCaseFileName'),
    'cgns': ('vtkIOCGNSReader', 'vtkCGNSReader', 'SetFileName'),
    'fluent': ('vtkIOGeometry', 'vtkFLUENTReader', 'SetFileName'),
    'tecplot': ('vtkIOGeometry', 'vtkTecplotReader', 'SetFileName'),
    'plot3d': ('vtkIOParallel', 'vtkMultiBlockPLOT3DReader', 'SetXYZFileName'),
    'xdmf': ('vtkIOXdmf2', 'vtkXdmfReader', 'SetFileName'),
    'netcdf': ('vtkIONetCDF', 'vtkNetCDFCFReader', 'SetFileName'),
    'png': ('vtkIOImage', 'vtkPNGReader', 'SetFileName'),
    'jpg': ('vtkIOImage', 'vtkJPEGReader', 'SetFileName'),
    'bmp': ('vtkIOImage', 'vtkBMPReader', 'SetFileName'),
    'tiff': ('vtkIOImage', 'vtkTIFFReader', 'SetFileName'),
    'ppm': ('vtkIOImage', 'vtkPNMReader', 'SetFileName'),
    'mha': ('vtkIOImage', 'vtkMetaImageReader', 'SetFileName'),
    'nii': ('vtkIOImage', 'vtkNIFTIImageReader', 'SetFileName'),
    'nrrd': ('vtkIOImage', 'vtkNrrdReader', 'SetFileName'),
    'mrc': ('vtkIOImage', 'vtkMRCReader', 'SetFileName'),
    'tga': ('vtkIOImage', 'vtkTGAReader', 'SetFileName'),
    'byu': ('vtkIOGeometry', 'vtkBYUReader', 'SetGeometryFileName'),
    'facet': ('vtkFiltersHybrid', 'vtkFacetReader', 'SetFileName'),
    'mni': ('vtkIOMINC', 'vtkMNIObjectReader', 'SetFileName'),
    'xyz': ('vtkIOLegacy', 'vtkSimplePointsReader', 'SetFileName'),
    'ucd': ('vtkIOGeometry', 'vtkAVSucdReader', 'SetFileName'),
    'geojson': ('vtkIOGeoJSON', 'vtkGeoJSONReader', 'SetFileName'),
    'gltf': ('vtkIOGeometry', 'vtkGLTFReader', 'SetFileName'),
    'vtpd': ('vtkIOXML', 'vtkXMLPartitionedDataSetReader', 'SetFileName'),
    'vtpc': ('vtkIOXML', 'vtkXMLPartitionedDataSetCollectionReader', 'SetFileName'),
}


def _leaves(data):
    if data is None:
        raise RuntimeError('reader returned no data')
    if not data.IsA('vtkCompositeDataSet'):
        return [data] if data.IsA('vtkDataSet') and data.GetNumberOfCells() else []
    iterator = data.NewIterator()
    iterator.SkipEmptyNodesOn()
    iterator.InitTraversal()
    leaves = []
    while not iterator.IsDoneWithTraversal():
        leaf = iterator.GetCurrentDataObject()
        if leaf.IsA('vtkDataSet') and leaf.GetNumberOfCells():
            leaves.append(leaf)
        iterator.GoToNextItem()
    return leaves


def _single_leaf(data, block):
    if block is None and data is not None and not data.IsA('vtkCompositeDataSet'):
        return data
    leaves = _leaves(data)
    if block is None and len(leaves) == 1:
        return leaves[0]
    if block is not None:
        try:
            index = int(block)
        except ValueError as exc:
            raise Unsupported('block must be a zero-based leaf number') from exc
        if 0 <= index < len(leaves):
            return leaves[index]
    raise Unsupported(f'select one nonempty leaf by number from {list(range(len(leaves)))}')


def _compat(request):
    from importlib import import_module
    from vtkmodules.vtkCommonCore import vtkVersion

    kind = request['format']
    if request.get('time') is not None or 'times' in request or 'extent' in request or 'object_kind' in request:
        raise Unsupported(f'{kind} supports static block and array selection')
    module, class_name, set_filename = COMPAT_READERS[kind]
    try:
        cls = getattr(import_module(f'vtkmodules.{module}'), class_name)
    except (ImportError, AttributeError) as exc:
        raise Unsupported(f'the installed VTK build lacks {class_name}') from exc
    reader = cls()
    errors = []
    reader.AddObserver('ErrorEvent', lambda *_: errors.append('VTK reader reported an error'))
    source = os.path.realpath(request['source'])
    if not os.path.isfile(source):
        raise FileNotFoundError(source)
    getattr(reader, set_filename)(source)
    if kind == 'plot3d':
        reader.BinaryFileOff()
    reader.Update()
    if reader.GetErrorCode() or errors:
        raise RuntimeError(f'VTK read failed ({reader.GetErrorCode()}): {errors}')
    leaves = _leaves(reader.GetOutputDataObject(0))
    if not leaves:
        raise Unsupported('reader found no nonempty mesh blocks')
    if len(leaves) > 256:
        raise Unsupported('more than 256 nonempty blocks')
    result = {
        'status': 'ok', 'backend': 'VTK', 'version': vtkVersion.GetVTKVersion(),
        'format': kind, 'times': [], 'blocks': [str(i) for i in range(len(leaves))],
        'default_block': '0', 'selective_path': 'vtk_full_read',
    }
    if request.get('inspect_only'):
        data = leaves[0]
    else:
        block = request.get('block', '0')
        data = _single_leaf(reader.GetOutputDataObject(0), block)
        destination = os.path.realpath(request['output'])
        if source == destination or os.path.exists(destination):
            raise Unsupported('output must be a new file distinct from the source')
        result.update(_extract_and_write_dataset(reader, kind, request, None, destination, None, block))
    result['available_arrays'] = {
        association: [attributes.GetArrayName(i) for i in range(attributes.GetNumberOfArrays())]
        for association, attributes in [('point', data.GetPointData()), ('cell', data.GetCellData())]
    }
    return result


def _enable_quadratic_exodus_fields(reader, request, arrays):
    data = _single_leaf(reader.GetOutputDataObject(0), None)
    types = data.GetDistinctCellTypesArray()
    if not any(21 <= types.GetValue(i) <= 29 for i in range(types.GetNumberOfValues())):
        return False
    enabled = False
    for association, prefix in [('point', 'PointResult'), ('cell', 'ElementResult')]:
        if request.get(association + '_arrays') is not None:
            continue
        for name in arrays[association]:
            if not getattr(reader, f'Get{prefix}ArrayStatus')(name):
                getattr(reader, f'Set{prefix}ArrayStatus')(name, 1)
                enabled = True
    return enabled


def _extract_and_write_dataset(reader, kind, request, time_value, output_path, object_kind, block):
    from vtkmodules.vtkIOXML import vtkXMLUnstructuredGridWriter
    from vtkmodules.vtkFiltersCore import vtkAppendFilter

    data = _single_leaf(reader.GetOutputDataObject(0), block if kind in COMPAT_READERS else None)
    original_type = data.GetClassName()
    if (kind in ('openfoam', 'openfoam_decomposed') and data.IsA('vtkPolyData')) or (kind == 'vtkhdf' and (data.IsA('vtkImageData') or data.IsA('vtkPolyData'))) or (kind in COMPAT_READERS and not data.IsA('vtkUnstructuredGrid')):
        convert = vtkAppendFilter()
        convert.AddInputData(data)
        convert.Update()
        data = convert.GetOutput()
    if not data.IsA('vtkUnstructuredGrid'):
        raise Unsupported(f'unsupported output type {data.GetClassName()}')
    if original_type in ('vtkImageData', 'vtkRectilinearGrid'):
        data = _implicit_cells_to_linear(data)
    field_data = data.GetFieldData()
    metadata = {}
    if kind == 'exodus' and object_kind != 'element_block':
        metadata['object_kind'] = object_kind
        metadata['object_name'] = block
        ids = [('point', 'ImplicitNodeId')]
        if object_kind == 'side_set':
            ids.append(('cell', 'ImplicitElementId'))
        for association, name in ids:
            attributes = getattr(data, 'Get' + association.title() + 'Data')()
            array = attributes.GetArray(name)
            if array is not None:
                metadata[name] = [array.GetVariantValue(j).ToString() for j in range(array.GetNumberOfValues())]
    for i in range(field_data.GetNumberOfArrays()):
        array = field_data.GetAbstractArray(i)
        name = array.GetName()
        if kind == 'exodus' and name in ('QA_Records', 'Info_Records'):
            continue
        supported = (kind == 'exodus' and name in ('ElementBlockIds', 'Title')) or (kind == 'vtkhdf' and name == 'Time' and array.GetNumberOfValues() == 1) or (kind == 'cgns' and name in ('Base/Zone', 'ispatch', 'issurface'))
        if kind == 'gltf':
            supported = name in ('BaseColorMultiplier', 'MetallicRoughness', 'Emissive', 'ForceOpaque', 'globalTransform')
            if name == 'globalTransform':
                identity = [float(i % 5 == 0) for i in range(16)]
                if [array.GetValue(i) for i in range(array.GetNumberOfValues())] != identity:
                    raise Unsupported('glTF requires identity node transforms')
        if not supported or (kind != 'gltf' and array.GetNumberOfComponents() != 1):
            raise Unsupported(f'unsupported dataset field data: {name}')
        metadata[name] = [array.GetVariantValue(j).ToString() for j in range(array.GetNumberOfValues())]
        if kind == 'vtkhdf' and name == 'Time' and time_value is not None and float(metadata[name][0]) != time_value:
            raise RuntimeError('VTKHDF selected time does not match payload time')
    copy = data.NewInstance()
    copy.ShallowCopy(data)
    copy.GetFieldData().Initialize()
    if kind == 'geojson':
        copy.GetCellData().RemoveArray('feature-id')
    for association in ('point', 'cell'):
        requested = request.get(association + '_arrays')
        if requested is not None:
            attributes = getattr(copy, 'Get' + association.title() + 'Data')()
            missing = [name for name in requested if not attributes.HasArray(name)]
            if missing:
                raise Unsupported(f'requested arrays are absent from selected block: {missing}')
            for i in reversed(range(attributes.GetNumberOfArrays())):
                name = attributes.GetArrayName(i)
                if name not in requested:
                    attributes.RemoveArray(name)
    data = copy
    writer = vtkXMLUnstructuredGridWriter()
    writer.SetFileName(output_path)
    writer.SetInputData(data)
    writer.SetDataModeToAscii()
    writer.SetCompressorTypeToNone()
    if writer.Write() != 1:
        raise RuntimeError(f'VTK output error {writer.GetErrorCode()}')
    return {
        'time': time_value,
        'output': output_path,
        'point_count': data.GetNumberOfPoints(),
        'cell_count': data.GetNumberOfCells(),
        'original_type': original_type,
        'metadata': metadata,
    }


def inspect_source(request):
    from vtkmodules.vtkCommonCore import vtkVersion
    from vtkmodules.vtkCommonExecutionModel import vtkStreamingDemandDrivenPipeline
    from vtkmodules.vtkIOHDF import vtkHDFReader
    from vtkmodules.vtkIOExodus import vtkExodusIIReader

    kind = request['format']
    source = os.path.realpath(request['source'])
    if not os.path.isfile(source):
        raise FileNotFoundError(source)

    if kind in ('openfoam', 'openfoam_decomposed'):
        decomposed = kind == 'openfoam_decomposed'
        case_dir, _, proc_names, ref_parent, time_dirs = _discover_openfoam_layout(source, decomposed)
        times = [t for t, _ in time_dirs]
        patches = _parse_openfoam_patches(os.path.join(ref_parent, 'constant', 'polyMesh', 'boundary'))
        point_arrays = []
        cell_arrays = []
        if time_dirs:
            first_time_dir = os.path.join(ref_parent, time_dirs[0][1])
            discovered = _scan_time_dir_fields(first_time_dir)
            for field_name, actual_name in sorted(discovered.items()):
                cls = _read_foam_header_class(os.path.join(first_time_dir, actual_name))
                if cls and cls.startswith('point'):
                    point_arrays.append(field_name)
                elif cls and cls.startswith(('vol', 'surface')):
                    cell_arrays.append(field_name)
                else:
                    cell_arrays.append(field_name)
        return {
            'status': 'ok',
            'backend': 'VTK',
            'version': vtkVersion.GetVTKVersion(),
            'format': kind,
            'times': times,
            'available_arrays': {'point': point_arrays, 'cell': cell_arrays},
            'blocks': patches,
            'default_block': 'internalMesh' if 'internalMesh' in patches else (patches[0] if patches else None),
            'partition_count': len(proc_names) if decomposed else 1,
            'selective_path': 'openfoam_directory_index',
        }

    readers = {'vtkhdf': vtkHDFReader, 'exodus': vtkExodusIIReader}
    if kind not in readers:
        raise Unsupported(f'unsupported format {kind}')
    reader = readers[kind]()
    errors = []
    reader.AddObserver('ErrorEvent', lambda *_: errors.append('VTK reader reported an error'))
    reader.SetFileName(source)
    reader.UpdateInformation()
    if reader.GetErrorCode() or errors:
        raise RuntimeError(f'VTK metadata error {reader.GetErrorCode()}: {source}: {errors}')
    info = reader.GetOutputInformation(0)
    key = vtkStreamingDemandDrivenPipeline.TIME_STEPS()
    times = [info.Get(key, i) for i in range(info.Length(key))] if info.Has(key) else []
    if kind == 'exodus':
        kinds = {'element_block': 'ElementBlock', 'node_set': 'NodeSet', 'side_set': 'SideSet'}
        objects = {
            k: [getattr(reader, f'Get{prefix}ArrayName')(i) for i in range(getattr(reader, f'GetNumberOf{prefix}Arrays')())]
            for k, prefix in kinds.items()
        }
        arrays = {
            assoc: [getattr(reader, f'Get{prefix}ArrayName')(i) for i in range(getattr(reader, f'GetNumberOf{prefix}Arrays')())]
            for assoc, prefix in [('point', 'PointResult'), ('cell', 'ElementResult')]
        }
        default_block = objects['element_block'][0] if objects['element_block'] else None
        return {
            'status': 'ok',
            'backend': 'VTK',
            'version': vtkVersion.GetVTKVersion(),
            'format': kind,
            'times': times,
            'available_arrays': arrays,
            'blocks': objects['element_block'],
            'objects': objects,
            'default_block': default_block,
            'selective_path': 'vtk_information',
        }

    arrays = {
        association: select_arrays(getattr(reader, 'Get' + association.title() + 'DataArraySelection')(), None)
        for association in ('point', 'cell')
    }
    return {
        'status': 'ok',
        'backend': 'VTK',
        'version': vtkVersion.GetVTKVersion(),
        'format': kind,
        'times': times,
        'available_arrays': arrays,
        'blocks': [],
        'default_block': None,
        'selective_path': 'vtk_information',
    }


def run(request):
    if request['format'] in COMPAT_READERS:
        return _compat(request)
    if request.get('inspect_only'):
        return inspect_source(request)

    from vtkmodules.vtkCommonCore import vtkVersion
    from vtkmodules.vtkCommonExecutionModel import vtkStreamingDemandDrivenPipeline
    from vtkmodules.vtkIOGeometry import vtkOpenFOAMReader
    from vtkmodules.vtkIOParallel import vtkPOpenFOAMReader
    from vtkmodules.vtkIOHDF import vtkHDFReader
    from vtkmodules.vtkIOExodus import vtkExodusIIReader

    kind = request['format']
    source = os.path.realpath(request['source'])
    if not os.path.isfile(source):
        raise FileNotFoundError(source)

    batch_mode = 'outputs' in request or 'times' in request
    if batch_mode:
        requested_times = request.get('times')
        raw_outputs = request.get('outputs')
        if not isinstance(requested_times, list) or not isinstance(raw_outputs, list) or not requested_times or len(requested_times) != len(raw_outputs):
            raise Unsupported('batch mode requires matching non-empty times and outputs lists')
        outputs = [os.path.realpath(path) for path in raw_outputs]
        if len(set(outputs)) != len(outputs):
            raise Unsupported('batch outputs must be distinct paths')
        for output in outputs:
            if source == output or os.path.exists(output):
                raise Unsupported('output must be a new file distinct from the source')
    else:
        output = os.path.realpath(request['output'])
        if source == output or os.path.exists(output):
            raise Unsupported('output must be a new file distinct from the source')
        outputs = [output]
        requested_times = [request.get('time')]

    readers = {'openfoam': vtkOpenFOAMReader, 'openfoam_decomposed': vtkPOpenFOAMReader, 'vtkhdf': vtkHDFReader, 'exodus': vtkExodusIIReader}
    if kind not in readers:
        raise Unsupported(f'unsupported format {kind}')

    staging_ctx = None
    effective_source = source
    discovered_times = None
    selective_path = 'vtk_direct'
    projection_pushed_down = False
    has_moving_mesh = False
    disable_selective = bool(request.get('disable_selective_view', False))

    try:
        if kind in ('openfoam', 'openfoam_decomposed') and not disable_selective:
            decomposed = kind == 'openfoam_decomposed'
            case_dir, has_system, proc_names, ref_parent, time_dirs = _discover_openfoam_layout(source, decomposed)
            if time_dirs:
                time_map = {t: name for t, name in time_dirs}
                discovered_times = [t for t, _ in time_dirs]
                resolved_times = []
                selected_time_names = []
                for req_t in requested_times:
                    t_val = discovered_times[0] if req_t is None else req_t
                    if t_val not in time_map:
                        raise Unsupported(f'time {t_val} is not present')
                    resolved_times.append(t_val)
                    if time_map[t_val] not in selected_time_names:
                        selected_time_names.append(time_map[t_val])

                req_point = request.get('point_arrays')
                req_cell = request.get('cell_arrays')
                explicit_projection = req_point is not None and req_cell is not None
                requested_fields = sorted(set(req_point) | set(req_cell)) if explicit_projection else None

                if requested_fields is not None:
                    ref_fields = _scan_time_dir_fields(os.path.join(ref_parent, selected_time_names[0]))
                    unknown = [f for f in requested_fields if f not in ref_fields]
                    if unknown:
                        raise Unsupported(f'unknown arrays: {sorted(unknown)}')



                mesh_roots = [os.path.join(case_dir, p) for p in proc_names] if proc_names else [case_dir]
                has_moving_mesh = any(
                    stat.S_ISDIR(_path_mode(os.path.join(root, name, 'polyMesh')))
                    for root in mesh_roots for _, name in time_dirs
                )
                if not has_moving_mesh and (explicit_projection or len(selected_time_names) < len(time_dirs)):
                    try:
                        staging_ctx = tempfile.TemporaryDirectory(prefix='isogaze-foam-view-')
                        effective_source, has_moving_mesh = _stage_openfoam_view(
                            staging_ctx.name,
                            case_dir,
                            has_system,
                            proc_names,
                            selected_time_names,
                            requested_fields,
                        )
                        requested_times = resolved_times
                        selective_path = 'openfoam_staged_view'
                        projection_pushed_down = explicit_projection
                    except PermissionError:
                        raise
                    except OSError:
                        if staging_ctx is not None:
                            staging_ctx.cleanup()
                            staging_ctx = None
                        effective_source = source
                        selective_path = 'vtk_direct_fallback'

        reader = readers[kind]()
        errors = []
        reader.AddObserver('ErrorEvent', lambda *_: errors.append('VTK reader reported an error'))
        diagnostics = None
        if request.get('confined') and kind in ('openfoam', 'openfoam_decomposed'):
            diagnostics = VtkDiagnostics(reader)
        warnings = diagnostics.warnings if diagnostics else list
        reader.SetFileName(effective_source)
        if kind in ('openfoam', 'openfoam_decomposed'):
            reader.CreateCellToPointOff()
            reader.CacheMeshOn()
        if kind == 'openfoam_decomposed':
            reader.SetCaseType(0)
            if selective_path == 'openfoam_staged_view' and hasattr(reader, 'ReadAllFilesToDetermineStructureOff'):
                reader.ReadAllFilesToDetermineStructureOff()
        reader.UpdateInformation()
        warnings()
        if reader.GetErrorCode() or errors:
            raise RuntimeError(f'VTK metadata error {reader.GetErrorCode()}: {source}: {errors}')
        info = reader.GetOutputInformation(0)
        key = vtkStreamingDemandDrivenPipeline.TIME_STEPS()
        reader_times = [info.Get(key, i) for i in range(info.Length(key))] if info.Has(key) else []
        times = discovered_times if discovered_times is not None else reader_times

        for req_t in requested_times:
            if req_t is not None and req_t not in reader_times:
                raise Unsupported(f'time {req_t} is not present')

        object_kind = None
        block = request.get('block')
        if kind == 'exodus':
            object_kind = request.get('object_kind', 'element_block')
            kinds = {'element_block': 'ElementBlock', 'node_set': 'NodeSet', 'side_set': 'SideSet'}
            if object_kind not in kinds:
                raise Unsupported(f'unsupported Exodus object kind {object_kind}')
            objects = {}
            for obj_key, prefix in kinds.items():
                names = [getattr(reader, f'Get{prefix}ArrayName')(i) for i in range(getattr(reader, f'GetNumberOf{prefix}Arrays')())]
                objects[obj_key] = names
                for name in names:
                    getattr(reader, f'Set{prefix}ArrayStatus')(name, int(obj_key == object_kind and name == block))
            if block not in objects[object_kind]:
                raise Unsupported(f'{object_kind} must be one of {objects[object_kind]}')
            if object_kind != 'element_block':
                reader.GenerateImplicitNodeIdArrayOn()
                reader.GenerateImplicitElementIdArrayOn()
            arrays = {}
            for association, prefix in [('point', 'PointResult'), ('cell', 'ElementResult')]:
                names = [getattr(reader, f'Get{prefix}ArrayName')(i) for i in range(getattr(reader, f'GetNumberOf{prefix}Arrays')())]
                requested = request.get(association + '_arrays')
                if requested is not None and set(requested) - set(names):
                    raise Unsupported(f'unknown {association} arrays: {sorted(set(requested) - set(names))}')
                if requested is not None or (object_kind == 'element_block' and request.get('exodus_results')):
                    for name in names:
                        getattr(reader, f'Set{prefix}ArrayStatus')(name, int(requested is None or name in requested))
                arrays[association] = names
        else:
            arrays = {
                association: select_arrays(getattr(reader, 'Get' + association.title() + 'DataArraySelection')(), request.get(association + '_arrays'))
                for association in ('point', 'cell')
            }
            if kind in ('openfoam', 'openfoam_decomposed'):
                patch = request.get('block', 'internalMesh')
                block = patch
                names = [reader.GetPatchArrayName(i) for i in range(reader.GetNumberOfPatchArrays())]
                if patch not in names:
                    raise Unsupported(f'patch must be one of {names}')
                reader.DisableAllPatchArrays()
                reader.SetPatchArrayStatus(patch, 1)

        extent = request.get('extent')
        if extent is not None:
            if kind != 'vtkhdf' or len(extent) != 6 or any(not isinstance(v, int) for v in extent):
                raise Unsupported('extent is supported only for VTKHDF image data as six integers')
            whole = info.Get(vtkStreamingDemandDrivenPipeline.WHOLE_EXTENT()) if info.Has(vtkStreamingDemandDrivenPipeline.WHOLE_EXTENT()) else None
            if whole is None or any(extent[2 * a] < whole[2 * a] or extent[2 * a + 1] > whole[2 * a + 1] for a in range(3)):
                raise Unsupported(f'extent {extent} is outside the whole extent {whole}')


            reader.UpdateInformation()
            reader.GetOutputInformation(0).Set(vtkStreamingDemandDrivenPipeline.UPDATE_EXTENT(), extent, 6)

        step_results = []
        for req_t, out_path in zip(requested_times, outputs):
            if kind == 'vtkhdf' and req_t is not None:
                reader.SetStep(reader_times.index(req_t))
                reader.Update()
            elif req_t is None:
                reader.Update()
            else:
                reader.UpdateTimeStep(req_t)
            warnings()
            if reader.GetErrorCode() or errors:
                raise RuntimeError(f'VTK payload error {reader.GetErrorCode()}: {source}: {errors}')
            if kind == 'exodus' and object_kind == 'element_block' and _enable_quadratic_exodus_fields(reader, request, arrays):
                if req_t is None:
                    reader.Update()
                else:
                    reader.UpdateTimeStep(req_t)
                if reader.GetErrorCode() or errors:
                    raise RuntimeError(f'VTK payload error {reader.GetErrorCode()}: {source}: {errors}')
            step_results.append(_extract_and_write_dataset(reader, kind, request, req_t, out_path, object_kind, block))

        topology_reused = kind in ('openfoam', 'openfoam_decomposed') and len(step_results) > 1 and not has_moving_mesh
        if batch_mode:
            return {
                'status': 'ok',
                'backend': 'VTK',
                'version': vtkVersion.GetVTKVersion(),
                'times': times,
                'selected_times': requested_times,
                'available_arrays': arrays,
                'results': step_results,
                'topology_reused': topology_reused,
                'projection_pushed_down': projection_pushed_down,
                'selective_path': selective_path,
                'warnings': warnings(),
            }
        first = step_results[0]
        return {
            'status': 'ok',
            'backend': 'VTK',
            'version': vtkVersion.GetVTKVersion(),
            'times': times,
            'available_arrays': arrays,
            'point_count': first['point_count'],
            'cell_count': first['cell_count'],
            'original_type': first['original_type'],
            'metadata': first['metadata'],
            'projection_pushed_down': projection_pushed_down,
            'selective_path': selective_path,
            'warnings': warnings(),
        }
    finally:
        if staging_ctx is not None:
            staging_ctx.cleanup()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument('--request')
    parser.add_argument('--response')
    args = parser.parse_args()
    if bool(args.request) != bool(args.response):
        parser.error('--request and --response must be supplied together')
    try:
        if args.request:
            with open(args.request, encoding='utf-8') as stream:
                request = json.load(stream)
        else:
            request = json.load(sys.stdin)
        result = run(request)
    except Unsupported as exc:
        result = {'status': 'unsupported', 'error': str(exc)}
    except Exception as exc:
        result = {'status': 'failed', 'error': str(exc)}
    encoded = json.dumps(result, allow_nan=False)
    if args.response:
        with open(args.response, 'x', encoding='utf-8') as stream:
            stream.write(encoded)
    else:
        print(encoded)
    return 0 if result['status'] == 'ok' else 1


if __name__ == '__main__':
    sys.exit(main())
