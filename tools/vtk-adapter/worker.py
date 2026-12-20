#!/usr/bin/env python3
"""Single-request VTK compatibility worker. JSON request on stdin; JSON result on stdout."""
import json
import argparse
import os
import sys

class Unsupported(Exception):
    pass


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


def run(request):
    from vtkmodules.vtkCommonCore import vtkVersion
    from vtkmodules.vtkCommonDataModel import vtkCompositeDataSet
    from vtkmodules.vtkCommonExecutionModel import vtkStreamingDemandDrivenPipeline
    from vtkmodules.vtkIOXML import vtkXMLUnstructuredGridWriter
    from vtkmodules.vtkFiltersCore import vtkAppendFilter
    from vtkmodules.vtkIOGeometry import vtkOpenFOAMReader
    from vtkmodules.vtkIOParallel import vtkPOpenFOAMReader
    from vtkmodules.vtkIOHDF import vtkHDFReader
    from vtkmodules.vtkIOExodus import vtkExodusIIReader

    kind = request['format']
    source = os.path.realpath(request['source'])
    output = os.path.realpath(request['output'])
    if not os.path.isfile(source):
        raise FileNotFoundError(source)
    if source == output or os.path.exists(output):
        raise Unsupported('output must be a new file distinct from the source')
    readers = {'openfoam': vtkOpenFOAMReader, 'openfoam_decomposed': vtkPOpenFOAMReader, 'vtkhdf': vtkHDFReader, 'exodus': vtkExodusIIReader}
    if kind not in readers:
        raise Unsupported(f'unsupported format {kind}')
    reader = readers[kind]()
    errors = []
    reader.AddObserver('ErrorEvent', lambda *_: errors.append('VTK reader reported an error'))
    reader.SetFileName(source)
    if kind in ('openfoam', 'openfoam_decomposed'):
        reader.CreateCellToPointOff()
    if kind == 'openfoam_decomposed':
        reader.SetCaseType(0)
    reader.UpdateInformation()
    if reader.GetErrorCode() or errors:
        raise RuntimeError(f'VTK metadata error {reader.GetErrorCode()}')
    info = reader.GetOutputInformation(0)
    key = vtkStreamingDemandDrivenPipeline.TIME_STEPS()
    times = [info.Get(key, i) for i in range(info.Length(key))] if info.Has(key) else []
    time = request.get('time')
    if time is not None and time not in times:
        raise Unsupported(f'time {time} is not present')
    if kind == 'exodus':
        object_kind = request.get('object_kind', 'element_block')
        kinds = {'element_block': 'ElementBlock', 'node_set': 'NodeSet', 'side_set': 'SideSet'}
        if object_kind not in kinds:
            raise Unsupported(f'unsupported Exodus object kind {object_kind}')
        objects = {}
        for key, prefix in kinds.items():
            names = [getattr(reader, f'Get{prefix}ArrayName')(i) for i in range(getattr(reader, f'GetNumberOf{prefix}Arrays')())]
            objects[key] = names
            for name in names:
                getattr(reader, f'Set{prefix}ArrayStatus')(name, int(key == object_kind and name == request.get('block')))
        block = request.get('block')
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
            if requested is not None:
                for name in names:
                    getattr(reader, f'Set{prefix}ArrayStatus')(name, int(name in requested))
            arrays[association] = names
    else:
        arrays = {association: select_arrays(getattr(reader, 'Get' + association.title() + 'DataArraySelection')(), request.get(association + '_arrays')) for association in ('point', 'cell')}
        if kind in ('openfoam', 'openfoam_decomposed'):
            patch = request.get('block', 'internalMesh')
            names = [reader.GetPatchArrayName(i) for i in range(reader.GetNumberOfPatchArrays())]
            if patch not in names:
                raise Unsupported(f'patch must be one of {names}')
            reader.DisableAllPatchArrays()
            reader.SetPatchArrayStatus(patch, 1)
    if kind == 'vtkhdf' and time is not None:
        reader.SetStep(times.index(time))
        reader.Update()
    elif time is None:
        reader.Update()
    else:
        reader.UpdateTimeStep(time)
    if reader.GetErrorCode() or errors:
        raise RuntimeError(f'VTK payload error {reader.GetErrorCode()}')
    data = reader.GetOutputDataObject(0)
    if data is None:
        raise RuntimeError('reader returned no data')
    if data.IsA('vtkCompositeDataSet'):
        iterator = data.NewIterator()
        iterator.SkipEmptyNodesOn()
        iterator.InitTraversal()
        leaves = []
        while not iterator.IsDoneWithTraversal():
            leaf = iterator.GetCurrentDataObject()
            if leaf.GetNumberOfCells():
                leaves.append(leaf)
            iterator.GoToNextItem()
        if len(leaves) != 1:
            raise Unsupported(f'expected one nonempty selected leaf, got {len(leaves)}')
        data = leaves[0]
    original_type = data.GetClassName()
    if (kind == 'openfoam' and data.IsA('vtkPolyData')) or (kind == 'vtkhdf' and (data.IsA('vtkImageData') or data.IsA('vtkPolyData'))):
        convert = vtkAppendFilter()
        convert.AddInputData(data)
        convert.Update()
        data = convert.GetOutput()
    if not data.IsA('vtkUnstructuredGrid'):
        raise Unsupported(f'unsupported output type {data.GetClassName()}')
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
        if kind == 'vtkhdf' and name == 'Time' and time is not None and float(metadata[name][0]) != time:
            raise RuntimeError('VTKHDF selected time does not match payload time')
    for i in range(field_data.GetNumberOfArrays()):
        array = field_data.GetAbstractArray(i)
        name = array.GetName()
        supported = (kind == 'exodus' and name in ('ElementBlockIds', 'Title')) or (kind == 'vtkhdf' and name == 'Time' and array.GetNumberOfValues() == 1)
        if not supported or array.GetNumberOfComponents() != 1:
            raise Unsupported(f'unsupported dataset field data: {name}')
        metadata[name] = [array.GetVariantValue(j).ToString() for j in range(array.GetNumberOfValues())]
        if kind == 'vtkhdf' and name == 'Time' and time is not None and float(metadata[name][0]) != time:
            raise RuntimeError('VTKHDF selected time does not match payload time')
    copy = data.NewInstance()
    copy.ShallowCopy(data)
    copy.GetFieldData().Initialize()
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
    writer.SetFileName(output)
    writer.SetInputData(data)
    writer.SetDataModeToAscii()
    writer.SetCompressorTypeToNone()
    if writer.Write() != 1:
        raise RuntimeError(f'VTK output error {writer.GetErrorCode()}')
    return {'status': 'ok', 'backend': 'VTK', 'version': vtkVersion.GetVTKVersion(), 'times': times, 'available_arrays': arrays, 'point_count': data.GetNumberOfPoints(), 'cell_count': data.GetNumberOfCells(), 'original_type': original_type, 'metadata': metadata}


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
