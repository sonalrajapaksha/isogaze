SetFactory("OpenCASCADE");
Cylinder(1) = {0, 0, 0, 0.1, 0, 0, 0.005};
Physical Surface("inlet") = {3};
Physical Surface("outlet") = {2};
Physical Surface("wall") = {1};
Physical Volume("fluid") = {1};
