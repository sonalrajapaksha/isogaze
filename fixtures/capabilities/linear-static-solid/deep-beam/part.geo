SetFactory("OpenCASCADE");
Box(1) = {0, -0.025, -0.025, 0.25, 0.05, 0.05};
Physical Surface("root") = {1};
Physical Surface("tip") = {2};
Physical Surface("sides") = {3, 4, 5, 6};
Physical Volume("beam") = {1};
