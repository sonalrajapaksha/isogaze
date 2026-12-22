SetFactory("OpenCASCADE");
length = 0.1;
radius = 0.005;
Cylinder(1) = {0, 0, 0, length, 0, 0, radius};
Physical Surface("inlet") = {3};
Physical Surface("outlet") = {2};
Physical Surface("wall") = {1};
Physical Volume("fluid") = {1};
