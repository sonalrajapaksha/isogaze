SetFactory("OpenCASCADE");
Box(1) = {0, -0.01, -0.01, 0.8, 0.02, 0.02};
Physical Surface("root") = {1};
Physical Surface("tip") = {2};
Physical Surface("sides") = {3, 4, 5, 6};
Physical Volume("beam") = {1};
