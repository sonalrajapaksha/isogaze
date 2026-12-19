#!/usr/bin/env python3
"""B04 synthetic 72-partition OpenFOAM adapter comparison."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
from vtkmodules.vtkIOXML import vtkXMLUnstructuredGridReader, vtkXMLUnstructuredGridWriter
from vtkmodules.vtkCommonCore import vtkVersion

ROOT = Path(__file__).resolve().parent.parent
TEMPLATE = ROOT/'fixtures/phase-04/openfoam-decomposed/processor0'
WORKER = ROOT/'tools/vtk-adapter/worker.py'
p=argparse.ArgumentParser()
p.add_argument('--partitions',type=int,default=72)
p.add_argument('--times',type=int,default=100)
p.add_argument('--trials',type=int,default=3)
p.add_argument('--trace',action='store_true',help='run extra macOS dyld diagnostics outside timed trials')
a=p.parse_args()
if a.partitions<1 or a.times<3 or a.trials<1: p.error('require positive partitions and trials and at least 3 times')

def make_case(case):
    case.mkdir(); (case/'case.foam').touch()
    points = (TEMPLATE/'constant/polyMesh/points').read_text()
    original = (TEMPLATE/'0/p').read_text()
    for rank in range(a.partitions):
        target = case/f'processor{rank}'
        shutil.copytree(TEMPLATE/'constant',target/'constant')
        shifted,n=re.subn(r'(?m)^\((\d+) (\d+) (\d+)\)$',lambda m:f'({int(m[1])+rank} {m[2]} {m[3]})',points)
        if n!=8: raise RuntimeError('point template changed')
        (target/'constant/polyMesh/points').write_text(shifted)
        for step in range(a.times):
            t=target/str(step);t.mkdir()
            (t/'p').write_text(original.replace('uniform 135;',f'uniform {1000+rank+100*step};'))
            (t/'q').write_text(original.replace('object p;', 'object q;').replace('uniform 135;',f'uniform {9000+rank+100*step};'))

def normalize(source, dest, selected):
    reader=vtkXMLUnstructuredGridReader(); reader.SetFileName(str(source)); reader.Update()
    grid=reader.GetOutput(); has_q=grid.GetCellData().GetArray('q') is not None
    if has_q == selected: raise RuntimeError('unexpected excluded field before normalization')
    grid.GetCellData().RemoveArray('q')
    writer=vtkXMLUnstructuredGridWriter(); writer.SetFileName(str(dest)); writer.SetInputData(grid); writer.SetDataModeToAscii(); writer.SetCompressorTypeToNone()
    if writer.Write()!=1: raise RuntimeError('normalization failed')

def verify(output, step, selected):
    reader=vtkXMLUnstructuredGridReader();reader.SetFileName(str(output));reader.Update();grid=reader.GetOutput()
    arr=grid.GetCellData().GetArray('p')
    if grid.GetNumberOfCells()!=a.partitions or grid.GetNumberOfPoints()!=8*a.partitions or tuple(grid.GetBounds())!=(0.,float(a.partitions),0.,1.,0.,1.) or arr is None: raise RuntimeError('mesh or field mismatch')
    cells=[]
    for i in range(a.partitions):
        cell=grid.GetCell(i)
        if cell.GetCellType()!=12 or cell.GetNumberOfPoints()!=8: raise RuntimeError('wrong cell topology')
        vertices=sorted(tuple(grid.GetPoint(cell.GetPointId(j))) for j in range(8))
        rank=int(min(v[0] for v in vertices))
        expected_vertices=sorted((float(rank+x),float(y),float(z)) for x in (0,1) for y in (0,1) for z in (0,1))
        pressure=arr.GetTuple1(i)
        if rank<0 or rank>=a.partitions or vertices!=expected_vertices or pressure!=1000+rank+100*step: raise RuntimeError('cell geometry or pressure mismatch')
        cells.append((rank,vertices,pressure))
    if sorted(c[0] for c in cells)!=list(range(a.partitions)): raise RuntimeError('duplicate or missing partitions')
    has_q=grid.GetCellData().GetArray('q') is not None
    if has_q == selected or (selected and (grid.GetCellData().GetNumberOfArrays()!=1 or grid.GetPointData().GetNumberOfArrays()!=0)): raise RuntimeError('unexpected arrays in output')
    return hashlib.sha256(json.dumps(sorted(cells),separators=(',',':')).encode()).hexdigest()

with tempfile.TemporaryDirectory(prefix='isogaze-foam-b04-') as temp:
    temp=Path(temp); case=temp/'case'
    estimated=a.partitions*(a.times*2+5)*8192
    if shutil.disk_usage(temp).free < estimated+512*1024**2: raise RuntimeError('insufficient free space for the synthetic fixture')
    make_case(case)
    files=[p for p in case.rglob('*') if p.is_file()]
    logical=sum(p.stat().st_size for p in files); allocated=sum(p.stat().st_blocks*512 for p in files)
    print(f'partitions={a.partitions} times={a.times} files={len(files)} logical_bytes={logical} allocated_bytes={allocated} reader_revision=b1c5fcf vtk_version={vtkVersion.GetVTKVersion()} worker_sha256={hashlib.sha256(WORKER.read_bytes()).hexdigest()}',file=sys.stderr)
    print('mode,trial,selected_times,elapsed_us,output_bytes,signature',flush=True)
    steps=[0,a.times//2,a.times-1]
    # Alternate order to avoid systematically favoring one side.
    for trial in range(a.trials):
        pair = {}
        for selected in ([True,False] if trial%2==0 else [False,True]):
            total=0; sizes=0; signatures=[]
            for step in steps:
                output=temp/f'out-{trial}-{int(selected)}-{step}.vtu'
                request={'format':'openfoam_decomposed','source':str(case/'case.foam'),'output':str(output),'time':float(step),'point_arrays':[],'cell_arrays':['p'] if selected else None}
                start=time.perf_counter_ns()
                result=subprocess.run([sys.executable,str(WORKER)],input=json.dumps(request),text=True,capture_output=True)
                if result.returncode: raise RuntimeError(result.stderr+'\n'+result.stdout)
                response=json.loads(result.stdout)
                if response.get('status')!='ok' or response['cell_count']!=a.partitions or response['point_count']!=8*a.partitions: raise RuntimeError('worker error or incorrect output')
                normalized=temp/f'normalized-{trial}-{int(selected)}-{step}.vtu'
                normalize(output, normalized, selected)
                total+=time.perf_counter_ns()-start
                sizes+=normalized.stat().st_size;signatures.append(verify(normalized,step,True));output.unlink();normalized.unlink()
            signature=hashlib.sha256(''.join(signatures).encode()).hexdigest()
            pair[selected] = signature
            print(f'{"selected" if selected else "baseline"},{trial},{"|".join(map(str,steps))},{total//1000},{sizes},{signature}',flush=True)
        if pair[True] != pair[False]: raise RuntimeError('selected and baseline results differ')

    if a.trace:
        if sys.platform != 'darwin': raise RuntimeError('dyld trace requires macOS')
        dylib=temp/'trace.dylib'
        subprocess.run(['clang','-dynamiclib','-O2','-o',str(dylib),str(ROOT/'tools/phase04_macos_io_trace.c')],check=True)
        for selected in (True,False):
            for step in steps:
                output=temp/f'trace-{int(selected)}-{step}.vtu'
                request={'format':'openfoam_decomposed','source':str(case/'case.foam'),'output':str(output),'time':float(step),'point_arrays':[],'cell_arrays':['p'] if selected else None}
                env=os.environ.copy();env['DYLD_INSERT_LIBRARIES']=str(dylib);env['ISOGAZE_TRACE_ROOT']=str(case.resolve())
                result=subprocess.run([sys.executable,str(WORKER)],input=json.dumps(request),text=True,capture_output=True,env=env)
                if result.returncode: raise RuntimeError(result.stderr+'\n'+result.stdout)
                stats={}
                for line in result.stderr.splitlines():
                    if line.startswith('ISOGAZE_TRACE '): stats.update(json.loads(line.split(' ',1)[1]))
                    elif line.startswith('ISOGAZE_TRACE_CHARS '): stats.update(json.loads(line.split(' ',1)[1]))
                if not stats or not stats.get('p_fopen') or not stats.get('p_fread_bytes'): raise RuntimeError('trace did not observe expected pressure reads')
                if not selected and not stats.get('q_fread_bytes'): raise RuntimeError('trace did not observe the baseline excluded-field control')
                normalized=temp/f'trace-normalized-{int(selected)}-{step}.vtu';normalize(output,normalized,selected);verify(normalized,step,True)
                print('trace '+json.dumps({'mode':'selected' if selected else 'baseline','time':step,**stats},sort_keys=True),file=sys.stderr)
                output.unlink();normalized.unlink()
