SetFactory("OpenCASCADE");
Cylinder(1) = {0, 0, 0, 0.08, 0, 0, 0.002};
Physical Surface("inlet") = {3};
Physical Surface("outlet") = {2};
Physical Surface("wall") = {1};
Physical Volume("fluid") = {1};
