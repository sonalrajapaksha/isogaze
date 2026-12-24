SetFactory("OpenCASCADE");
Box(1) = {0, 0, 0, 0.008, 0.008, 0.12};
Physical Surface("inlet") = {5};
Physical Surface("outlet") = {6};
Physical Surface("wall") = {1, 2, 3, 4};
Physical Volume("fluid") = {1};
